# rContact v0.1.0 — internal code & security review

Scope: `crates/rcontact-core`, `crates/rcontact-import`,
`apps/rcontact-app` (Tauri backend + React UI).
This is an internal review, **not** an independent third-party audit.

## Automated checks

| Check | Result |
|---|---|
| `cargo audit` (RustSec) | 0 vulnerabilities. 7 "unmaintained" warnings, all transitive through Tauri / `keyring` on Linux (`chrono`, `zbus_names`, `zvariant`, `zvariant_derive`); no fix available upstream yet. |
| `npm audit` | 0 vulnerabilities. |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --check` | clean |
| `unsafe` in project code | 0 |

`rusqlite` was upgraded 0.32 → 0.41 (bundled SQLite) to fix RUSTSEC-2026-0459
in `libsqlite3-sys` 0.30; the MSRV is now Rust 1.89.

## Fixed in this review

**Medium**

- *Sync: forged deletions.* Tombstones were unauthenticated, so the sync server
  (or anyone with the token) could delete any record on every device by sending
  `deleted: true`. Deletions now carry an XChaCha20-Poly1305 tombstone bound to
  `vault_id + record_id` with its own AAD; unverified deletes are rejected.
  Older vaults' empty tombstones are sealed (and queued for re-push) on open.
- *Sync: plain-HTTP allow-list bypass.* `http://127.0.0.1@evil.example`,
  `http://10.evil.example`, `http://100.1.2.3` (public) etc. were treated as
  "local", which would have sent the sync token in clear text. The URL is now
  parsed properly; only loopback, RFC 1918, `100.64/10`, IPv6 ULA and `.local`
  hosts may use `http://`, and URLs with embedded credentials are refused.
- *KDF denial of service.* Argon2 parameters from a vault file or a key bundle
  downloaded from the server were not bounded. Now capped (≤ 1 GiB memory,
  ≤ 64 passes, ≤ 16 lanes, salt ≥ 16 bytes).
- *Auto-lock only in React.* The Rust backend now locks the vault itself after
  11 minutes without activity (UI heartbeat or any vault command) and tells the
  UI with a `vault-locked` event.
- *File permissions.* New vaults and backups are created `0600` (no
  create-after-exists race); existing vaults are tightened on open; the sync
  server database is `0600`.
- *Vulnerable SQLite* (RUSTSEC-2026-0459) — see above.

**Low**

- Decrypted contacts and the search index are zeroized when the vault locks.
- Locking wipes a copied secret still on the clipboard (only if unchanged);
  the auto-clear delay is capped at 120 s.
- Website "Open": hands the OS the parsed, canonical `http(s)` URL (never the
  raw text); `host:port` works; more schemes tested as rejected.
- CSP tightened (`script-src 'self'`, `object-src 'none'`, `frame-src 'none'`,
  `base-uri 'self'`, `form-action 'none'`).
- Sync server: `subtle` constant-time compare of SHA-256 token digests;
  SQLite `busy_timeout`; DB work moved off the async executor
  (`spawn_blocking`); max 50 000 envelopes per push; negative `since` clamped.
- Vault ids are validated before being put into request paths (client).
- New master passwords need 8+ characters in every Tauri command (was 4 for
  create / import).
- `.MDB` files are read directly by the built-in pure-Rust `jetdb` reader (no external `mdb-export` process).
- Removed production `expect()` in the importer CLI and lossy `as` casts for
  timestamps.

## Verified as already sound

- Argon2id 64 MiB / t=3 / p=1, 16-byte `OsRng` salt (OWASP minimum is
  19 MiB / t=2).
- XChaCha20-Poly1305 with a fresh 192-bit `OsRng` nonce per encryption; AAD
  binds each record to `vault_id|record_id` and the key bundle to `vault_id`.
- Keys in `Zeroizing`; passwords wrapped in `Zeroizing` at every IPC entry
  point; credentials and password history `ZeroizeOnDrop`; TOTP secrets wiped.
- Password generator: `OsRng` + `gen_range` (rejection sampling, no modulo bias).
- All SQL is parameterised; no string-built queries.
- Sync server errors are generic (`internal error`); details only in server logs.
- Capabilities are minimal (`core:default`, dialog open/save; mobile adds only the barcode-scanner scan/permission commands); clipboard,
  opener and updater are driven from Rust only.

## Device pairing (QR / setup code)

- Payload `rcontact://pair?v=1&url=…&vault=…&name=…&token=…` holds only the
  sync server address, vault id/name and sync token. **Never** the master
  password, data key or any contact/login data (unit-tested). Someone who sees
  the code can fetch the still-encrypted vault from the server but cannot open
  it without the master password — treat it like the sync token it contains.
- Parsed with a real URL parser and validated strictly: scheme/host must be
  `rcontact://pair`, no userinfo/port/fragment, unknown or duplicate fields
  rejected, version must be 1, URL must pass the same `https://`-or-LAN rule as
  sync (so `http://127.0.0.1@evil.example` etc. are refused), vault id charset
  and length checked, token printable-ASCII ≤ 256, name ≤ 100 without control
  characters, whole code ≤ 2048 bytes.
- The QR SVG is rendered locally in Rust (`qrcode` crate) and shown through an
  `<img src="data:…">` (CSP already allows `data:` images only); no network and
  no innerHTML. The token never reaches the web layer on the desktop: "Copy
  Setup Code" is copied from Rust with the normal clipboard auto-clear and
  wipe-on-lock. The preview shown after scanning omits the token.
- Joining refuses a vault that is already on the device, and removes the
  half-created file on any failure (wrong password, bad token, offline).
- Camera access is only requested when the user taps **Scan Setup QR**
  (`NSCameraUsageDescription`); the capability is scoped to iOS/Android.

## Known limitations / trade-offs

- The server can withhold updates or replay an older genuine version of a
  record (rollback); it can't read or invent content. Envelope `updated_at` /
  `device_id` are unauthenticated metadata used for merge ordering.
- The server learns record count, sizes, timestamps, device ids and deletions.
- A global sync token gives access to every vault on that server — prefer
  per-vault tokens. There is no rate limiting; use long random tokens
  (`openssl rand -hex 32`) and put the server behind a TLS proxy.
- Plaintext shown in the UI lives in the web view's JS heap and can't be
  zeroized. Passwords sent over IPC are copied by Tauri's serializer.
- Quick Unlock = whoever can unlock the OS account can open that vault. On
  iPhone the key is a `WhenUnlockedThisDeviceOnly` Keychain item and Rust
  requires a Face ID / device-passcode check before reading it, so anyone who
  knows the iPhone passcode can open the vault on that phone.
- App PIN: the key is wrapped with Argon2id(PIN); a 4–6 digit PIN is weak
  against offline guessing if the stored bundle is extracted from the
  credential store, so the 5-try limit (kept in a plain app-data file) only
  slows on-device guessing. Prefer 6+ digits.
- Passphrase mode uses a 432-word list (~8.75 bits/word): the default
  4 words + digit is ≈ 40 bits. Use 6+ words, or the random mode (16 chars
  ≈ 95 bits), for anything important.
- `export_vault_backup` / `import_mdb` accept any path from the web layer (the
  UI gets it from a file dialog). Backups are encrypted and never overwrite.
- Deletions made by builds from before this review (empty tombstones) are
  ignored by updated clients until the deleting device opens its vault with the
  new build, which re-seals and re-pushes them automatically on the next sync.
