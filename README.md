# rContact

**A friendly, encrypted address book and password keeper for Windows, macOS, Linux and iPhone.**

rContact started as a modern replacement for **METZ Phones Pro v8.00** — the
classic Windows contact manager — and doubles as a simple, secure password
keeper. It keeps the familiar layout (vault picker, A–Z strip, contact list,
card view) and adds strong encryption, a Logins tab, and optional self-hosted
sync between your devices.

[![CI](https://github.com/mjoconr/rContact/actions/workflows/ci.yml/badge.svg)](https://github.com/mjoconr/rContact/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Manual:** [mjoconr.github.io/rContact](https://mjoconr.github.io/rContact/) — usage and manual for installing, vaults, the contact list, sync and more.

## Contents

- [Features](#features)
- [Security model](#security-model)
- [Install](#install)
- [Importing a METZ Phones Pro database](#importing-a-metz-phones-pro-database)
- [Everyday features](#everyday-features)
- [Using sync between devices](#using-sync-between-devices)
- [Self-hosting the sync server](#self-hosting-the-sync-server)
- [Building from source](#building-from-source)
- [Releasing (maintainers)](#releasing-maintainers)
- [Project layout](#project-layout)
- [Roadmap](#roadmap)
- [Code Signing Policy](#code-signing-policy)
- [Privacy](#privacy)
- [License](#license)

## Features

- Familiar layout: vault picker, A–Z strip, yellow/white contact list, and a
  card with **Overview / Record / Logins / Address / Phone / Email / Notes** tabs (Overview lists every populated field; tap a row to jump to its edit tab).
- **Logins tab** with big *Show/Hide*, *Copy Username*, *Copy Password*
  (the clipboard clears itself after 30 seconds), an **Open** button for the
  website, a one-click *Generate Password* button with **⚙ Options**
  (random or passphrase), **password history** and built-in **2FA codes** (TOTP).
- Finds passwords typed into free-text **Notes** and offers a one-click
  "Move into a Login" (the original note is never changed).
- **Separate encrypted vaults** — keep Home, Office, etc. apart, each with its
  own master password — and **Move…** a contact into another vault (e.g. a
  shared company vault) without ever carrying over your notes or passwords by
  accident (optionally keeping a linked copy).
- **One-click encrypted backup** and a printable **Emergency Sheet**.
- **Quick Unlock** with the system keychain (optional, per vault, per device).
- Windows, macOS, Linux and iPhone from one codebase (Tauri 2 + React).
- On desktop, closing the window hides rContact and leaves it running. Starting it again brings the window back. Windows and Linux keep a tray icon with **Show** and **Quit** (**File → Exit** / **Ctrl+Q** also quits); macOS uses the Dock (no menu-bar icon). Auto-lock still runs while the window is hidden.
- Optional **self-hosted, zero-knowledge sync server** with quiet
  **background sync** — your server never sees your data.
- **Automatic update checks** with signed updates on desktop.
- Imports METZ Phones Pro v8.00 `.MDB` databases.

## Security model

| What | How |
|---|---|
| Master password → key | **Argon2id** (64 MiB, 3 passes, 1 lane) with a random 128-bit salt — above the OWASP minimum. Parameters read from a vault file or the sync server are bounds-checked (≤ 1 GiB) so a hostile file can't exhaust memory. |
| Vault data key | Random 256-bit key, wrapped (encrypted) by the password-derived key |
| Every record | **XChaCha20-Poly1305**, random 192-bit nonce, bound to `vault_id + record_id` (AEAD) so records can't be swapped or silently edited |
| What is encrypted | **Everything**: names, companies, addresses, phones, custom fields, categories, notes, call log, logins, the vault name, the sync token |
| On disk | The `.vault` file (SQLite) holds only IDs, timestamps and ciphertext. Tests assert the raw file contains no plaintext. On macOS/Linux vault files and backups are owner-only (`0600`). |
| In memory | Decrypted only while unlocked; keys and decrypted contacts are zeroized on lock. Two-tier locking: the vault unlocks once per app launch and locks when a new local calendar day starts (or, if you prefer, after 1–240 minutes idle), enforced again by the Rust backend a minute later even if the window stops responding. Saved login passwords never reach the UI inside contacts: Show / Copy asks for Face ID / Touch ID / the app PIN every time, or — on devices without those — the master password, which then lasts for a configurable window (30 minutes by default). Locking also wipes a copied password still on the clipboard. |
| Sync server | Stores only encrypted envelopes and never sees your master password or keys ("zero-knowledge"). Deletions carry an encrypted, authenticated tombstone, so the server can't forge deletes. It *can* still withhold or replay older versions of a record — see "Known limitations". |
| Logs / CLI output | Only counts — never names, notes or passwords. |
| Search | Passwords are never indexed; passwords found in notes are masked (`••••••`) in previews. |
| Updates | Downloaded from GitHub Releases and verified against a minisign signature before install. |
| Sharing between vaults | The copy is re-encrypted under the target vault's key; keys are never shared. Notes and logins are excluded unless you tick them. |
| Quick Unlock (optional) | Off by default. When on, the vault key is kept in the OS keychain/credential store of that device; turning it off deletes it. |
| Backups | A byte-for-byte consistent copy of the encrypted vault file (SQLite `VACUUM INTO`) — never decrypted. |

> ⚠️ **There is no password recovery.** If you forget a vault's master password
> its contents cannot be recovered by anyone — including you and the author.
> Write it down and keep it somewhere safe.

This is a personal project and has **not had an independent security audit**
(an internal code review + `cargo audit` / `npm audit` / strict clippy pass is
done before each release). Review the code in `crates/rcontact-core` if that
matters to you.

**Known limitations** (by design, for a small self-hosted tool):

- The sync server sees record UUIDs, timestamps, device ids, record sizes and
  which records are deleted — never contents.
- A malicious sync server (or anyone with the sync token) cannot read or forge
  records, but can withhold updates or re-serve an *older* genuine version of a
  record (rollback). It cannot invent new content.
- Plaintext lives in the web view's memory while you look at a contact; the
  browser engine's garbage-collected strings can't be zeroized.
- Quick Unlock stores the vault key in the OS keychain; anyone who can unlock
  your OS account can unlock that vault.

## Install

Download the installer for your system from the
[**Releases page**](https://github.com/mjoconr/rContact/releases/latest):

| System | Download |
|---|---|
| **Windows** 10/11 | `rContact_x.y.z_x64-setup.exe` (installer) or `.msi` |
| **macOS** (Apple Silicon) | `rContact_x.y.z_aarch64.dmg` |
| **macOS** (Intel) | `rContact_x.y.z_x64.dmg` |
| **Linux** | `.AppImage` (any distro) or `.deb` (Debian/Ubuntu) |
| **iPhone** | Build it yourself — see [iPhone](#iphone). |

> **First launch warnings.** Release builds are not (yet) code-signed with an
> Apple or Microsoft certificate. On macOS, right-click the app → **Open** the first
> time (or run `xattr -dr com.apple.quarantine /Applications/rContact.app`). On
> Windows, SmartScreen may say "unknown publisher" → **More info → Run anyway**.

### Automatic updates

On desktop, rContact quietly checks GitHub Releases shortly after it starts. When
a newer version exists a banner appears — **"rContact vX.Y.Z is available"** — with
**Update & Restart** and **Dismiss** buttons. You can also press
**Settings → Check for Updates** at any time. Updates are signature-checked
before installing. If you are offline the check silently does nothing.

Builds made without the updater signing key (for example your own local builds)
show *"Auto-updates aren't configured in this dev build."* instead.

### Where your vaults live

Each vault is a single `.vault` file:

| OS | Vault folder |
|---|---|
| macOS | `~/Library/Application Support/io.github.mjoconr.rcontact/vaults/` |
| Windows | `%APPDATA%\io.github.mjoconr.rcontact\vaults\` |
| Linux | `~/.local/share/io.github.mjoconr.rcontact/vaults/` |

Back this folder up like any other important file — copies are safe to store
anywhere because they are encrypted.

## Importing a METZ Phones Pro database

rContact can import METZ Phones Pro v8.00 `.MDB` files (the "METZPHO v800"
format). The importer runs **locally**, reads the database straight into memory
(no plaintext CSV is written to disk) and never modifies your original file.

**No extra software needed:** `.MDB` import is built in (pure Rust) and works out of
the box on Windows, macOS and Linux. You do **not** need to install `mdbtools` or any
other program.

Close METZ Phones Pro first (a leftover `.ldb` lock file means it is still open).

### In the app

1. On the lock screen, click **Import a .MDB database…** (under the New Vault /
   Add Synced Vault buttons) — or, once a vault is open, **⚙ Settings → Import .MDB database…**
2. Choose your `.MDB` file, name the new vault and choose a master password.
3. rContact shows a summary of what was imported. Each `.MDB` becomes its own vault.

Import is desktop-only.

### On the command line

```bash
cargo build --release -p rcontact-import        # or download rcontact-import from the Releases page
BIN=target/release/rcontact-import

# 1. Optional: structure-only check (row counts and field groups — no data shown)
$BIN --mdb /path/to/contacts.MDB --inspect

# 2. Import each database into its own vault (prompts for a master password twice)
$BIN --mdb /path/to/Home.MDB   --vault home.vault   --name "Home"
$BIN --mdb /path/to/Office.MDB --vault office.vault --name "Office"
```

For scripts, set `RCONTACT_VAULT_PASSWORD` instead of being prompted. You can
also import an already-exported directory of CSV files with `--csv-dir DIR`.
The CLI prints **only counts** (contacts, phones, categories, …, and how many
notes appear to contain passwords). Copy the resulting `.vault` files into the
[vault folder](#where-your-vaults-live).

<details>
<summary>How METZ fields are mapped</summary>

Mapping is driven by `metatable.metagroup`: `1000` categories; `1001` phones
(`subfield` 0 = number, 2024 = extension, attached to the phone with the same
contact + metatableid; labels containing "Email"/"WWW" go to email/web); `1002`
email; `1003` addresses (`subfield` 3007 = street, 3001 = city, 3006 = state,
3011 = postcode, 3003 = country); `1004` dates; `2032` web site. Any other group
or unknown sub-field code is kept and shown under **Overview** so nothing is lost.
Dynamic addresses/phones that exactly repeat the main record's primary address or
phone (+ext) are dropped (reported as "duplicates skipped"). `custom1`–`4` labels
come from the `status` table.
</details>

> `*.mdb`, `*.vault` and `*.sqlite` files are git-ignored. Never commit real data.

## Everyday features

### Logins: generator, history and 2FA codes

- **🎲 Generate Password** fills in a new password in one click using your
  saved generator settings. **⚙ Options** opens the rules: *Random* (length
  8–64, upper/lower/numbers/symbols, "avoid look-alikes" which leaves out
  `0 O o 1 l I`) or *Passphrase* (3–8 easy words such as `Maple-Otter7-Cloud-Sunny`
  from a built-in word list), with a live preview and **Use Password**. At least
  one character of every enabled class is always included.
- **History (N)** appears once a login's password has been changed. Every time
  you save a new password, the previous one is kept (up to 20, newest first,
  masked until you press **Show**). History is merged — never dropped — when two
  devices sync.
- **2FA Code (Off / On)** turns on time-based codes (RFC 6238, the 6-digit codes
  from Google Authenticator & co.). Paste the setup key (e.g. `JBSW Y3DP EHPK 3PXP`)
  or the full `otpauth://totp/...` link; rContact shows a big live code with a
  countdown and a **Copy Code** button. Turning it off removes the secret.

> Storing 2FA secrets next to the password is convenient but means one vault
> holds both factors. For your most important accounts consider keeping 2FA on
> a separate device.

### Move to another vault

Open a contact and press **⇪ Move…** to move it into another vault — for example
a shared *Company* vault that is the single place to keep it up to date. The
dialog is titled **Move to another vault**:

1. Pick the destination vault and type its master password (only needed once per
   session).
2. Choose **Include Notes** and **Include Logins** — both are **off by default**,
   so private passwords in notes or logins are never carried over by accident.
3. Press **Move Contact**.

rContact writes the contact into the destination vault **first** (encrypted with
*that* vault's own key — your vault's key never leaves your vault) and only after
that succeeded removes it from this vault. The removal is stored as a delete
"tombstone", so sync also removes the contact from your other devices that use
this vault. The list refreshes, the next contact is selected, and you see
`Moved to "<Vault>"`.

If the contact has Notes or Logins that you left unticked, an amber warning
appears: *"This contact has Notes/Logins that are unchecked and won't be moved…"*
— tick them to include them, or tick the secondary **Keep a copy in this vault**
option.

**Keep a copy in this vault** (unchecked by default) turns the button into
**Copy Contact**: the contact stays here and a linked copy is kept in the other
vault (the earlier "share" behaviour). Contacts with such a linked copy show a
small **Shared** badge, and moving or copying again updates that same copy
instead of creating another one; notes/logins already in that copy are left
alone unless you tick the boxes.

### Backup and Emergency Sheet

**⚙ Settings → 💾 Export Encrypted Backup** saves a consistent copy of the vault
file wherever you choose (a USB stick, another disk, or on iPhone **Files** /
**iCloud Drive**). It is still fully encrypted and opens with the same master
password. On iPhone, **Restore Encrypted Backup…** copies a `.vault` file from
Files back onto the device.

**🖨 Print Emergency Sheet** prints a high-contrast page with the vault name,
Vault ID, sync server, recovery steps and blank lines to **write the master
password by hand**. It never prints the password or any vault contents.

### Quick Unlock (optional)

**⚙ Settings → Quick Unlock** (on iPhone: **Security — Face ID & PIN**; enter
the master password once) stores the vault's key in the operating system's
credential store so the lock screen shows **⚡ Quick Unlock** (iPhone: **Unlock
with Face ID / Passcode**). Turning it off deletes the stored key immediately.
On iPhone you can also tick **Unlock with Face ID / Passcode next time** on the
lock screen. The master password always still works.

**App PIN (optional).** A 4–12 digit PIN just for rContact. The PIN is never
stored: the vault key is wrapped with Argon2id(PIN) and kept in the same
credential store. Five wrong PINs delete it and the master password is needed.

Changing the master password turns off Quick Unlock and the PIN on that device.

| Platform | Where the key is kept | Status |
|---|---|---|
| macOS | Login Keychain | Compiles in CI; **not yet tested on a Mac**. No Touch ID prompt yet — access is protected by your macOS login/Keychain. |
| Windows | Credential Manager | Compiles in CI; **not yet tested on Windows**. No Windows Hello prompt yet — protected by your Windows login. |
| Linux | Secret Service (GNOME Keyring, KWallet) | Built and unit-tested; on machines without a keyring daemon it shows a friendly "keychain isn't available" message. |
| iPhone | Keychain, `WhenUnlockedThisDeviceOnly` (never iCloud Keychain or backups to another phone) | Face ID with **device passcode fallback** (`tauri-plugin-biometric`, `allowDeviceCredential`), checked in Rust before the key is read. Needs `NSFaceIDUsageDescription` (in `src-tauri/Info.ios.plist`). **Not yet tested on a real iPhone.** |

Anyone who can sign in to your computer account could use Quick Unlock, so only
turn it on for a device that is yours alone.

## Using sync between devices

Sync is optional. Without it, everything stays on the device.

1. [Self-host the sync server](#self-hosting-the-sync-server) (or run it on a
   machine reachable over [Tailscale](https://tailscale.com/)).
2. On the first device: open the vault → **⚙ Settings →** enter the server
   address and token → **Save**, then press **⟳ Sync**.
3. On another device, the easy way: on the first device press **⚙ Settings → Sync →
   Pair iPhone (QR Code)**; on the new device choose **Connect to Existing Vault**
   (lock screen) → **Scan Setup QR** (or **Paste Setup Code** — the first device
   has a **Copy Setup Code** button), then type the vault's master password once.
   The QR/setup code contains the sync server address, vault id and sync token —
   **never the master password** — so keep it private and close the window when
   done. (The manual way still works: **Add a synced vault by typing the
   details…** with the server, token and **Vault ID**.)

**Invite codes (one step, for someone else's vault).** A sync-server admin can mint
an invite code (`rvault-invite:v1:…`: server address, vault id and token — never a
password). The new user installs rContact, creates a vault with their own master
password, imports their contacts, then opens **⚙ Settings → Sync → Use an Invite
Code**, pastes the code (or taps **Scan QR** on iPhone) and presses **Connect &
Sync**. The vault takes the invite's vault id, re-locks its contents under it
(that is why the master password is asked once more) and pushes everything. Only
a vault that has never synced can adopt an invite.

Once sync is set up, rContact syncs **automatically**: shortly after unlocking,
a few seconds after you save or delete a contact, and every 5 minutes while the
vault is open. Background syncs never pop up errors — the toolbar just shows
"Synced 2m ago" or "Offline — will retry". The **⟳ Sync** button still syncs
on demand.

**Live updates.** While a vault is unlocked, rContact keeps one connection open
to the sync server (Server-Sent Events, `GET /v1/vaults/{id}/events`, rVaultSync
v0.2.0+). When another device pushes, the server sends only a sequence number —
never any data — and this device pulls and shows the change within a second or
two, without touching a contact you are in the middle of editing. Coming back to
the app (iPhone foreground, window focus) also syncs straight away, since iOS
suspends open connections in the background. Against an older server without
`/events` live push quietly turns itself off and everything else keeps working.

**Conflicts.** Offline edits merge field by field (phone changed on the PC +
note changed on the iPhone → both kept). If the *same* field changed on both,
the newer edit wins and the other version is kept as a "conflict copy" contact.
If the same login changed on both, both passwords are kept as separate logins —
a password is never silently dropped.

## Self-hosting the sync server

The sync server now lives in its own repository:
**[rVaultSync](https://github.com/mjoconr/rVaultSync)** (`rvault-sync-server`),
one tiny, app-agnostic, zero-knowledge sync server (Axum + SQLite) that serves
rContact and other vault apps. It is a drop-in replacement for the old
`rcontact-sync-server`: same wire protocol, same database and same per-vault
tokens, so existing synced vaults keep working unchanged.

`rvault-sync-server` stores only encrypted envelopes, so even a compromised
server cannot read your data. It must be served over **HTTPS** — the app
refuses plain `http://` except for `localhost`, private LAN IP addresses
(`10.x`, `172.16–31.x`, `192.168.x`, IPv6 `fd…`), `*.local` names and
Tailscale (`100.64–127.x`) addresses. Host names that merely *start* with
those numbers are rejected, as are URLs with a `user:password@` part.

For installation, the hardened systemd unit, HTTPS with Caddy, managing vaults
and per-vault tokens over SSH, backups, Proxmox LXC deployment and the
checksum-verifying automatic updater, follow the
[rVaultSync README](https://github.com/mjoconr/rVaultSync#readme). Prebuilt
Linux x86_64 and arm64 binaries are on the
[rVaultSync Releases page](https://github.com/mjoconr/rVaultSync/releases).

**API.** `GET /health`, `GET /v1/vaults/{vault_id}/pull?since={seq}`,
`POST /v1/vaults/{vault_id}/push` (per-vault Bearer token). The server keeps
only the latest encrypted version of each record and rejects stale pushes
(HTTP 409) so clients pull, merge and retry.

## Building from source

Common requirements:

- **Rust** stable ≥ 1.89 — <https://rustup.rs>
- **Node.js** 20+ and npm
- Tauri prerequisites for your OS — <https://v2.tauri.app/start/prerequisites/>

```bash
git clone https://github.com/mjoconr/rContact.git
cd rContact

cargo test                                   # core + importer (no GUI libraries needed)
cd apps/rcontact-app && npm ci && npm run build && cd ../..
cargo test --workspace                       # also builds/tests the Tauri backend
```

`cargo build` / `cargo test` at the repo root only touch the two pure-Rust
crates; add `--workspace` to include the desktop app.

### macOS

Install Xcode (or `xcode-select --install`), then:

```bash
cd apps/rcontact-app
npm ci
npm run tauri dev       # development window
npm run tauri build     # .app + .dmg under target/release/bundle/
```

### Windows

Install [Rust (MSVC toolchain)](https://rustup.rs), the
*Visual Studio Build Tools* ("Desktop development with C++") and Node.js.
WebView2 is preinstalled on Windows 10/11.

```powershell
cd apps\rcontact-app
npm ci
npm run tauri build     # .msi and NSIS .exe under target\release\bundle\
```

### Linux

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev \
  libayatana-appindicator3-dev libssl-dev libxdo-dev libdbus-1-dev pkg-config patchelf build-essential
cd apps/rcontact-app
npm ci
npm run tauri build     # .deb and .AppImage under target/release/bundle/
```

### iPhone

Requires a Mac with Xcode and an Apple developer team.
**Step-by-step guide: [docs/IOS_BUILD.md](docs/IOS_BUILD.md).**

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd apps/rcontact-app
npm run tauri ios init       # generates the Xcode project in src-tauri/gen/apple
npm run tauri ios dev        # simulator or connected iPhone
npm run tauri ios build      # archive for TestFlight / device
```

### Android

Built by GitHub Actions: run the **Release** workflow with **android_only** ticked to get a signed `.aab` for Google Play as a workflow artifact.
**Details (signing, versionCode, first Play upload): [docs/ANDROID_BUILD.md](docs/ANDROID_BUILD.md).**

Set your Apple Team in Xcode (*Signing & Capabilities*) or via
`bundle.iOS.developmentTeam` in `tauri.conf.json`. The bundle identifier
(`io.github.mjoconr.rcontact`) must be one you own — change `identifier` in
`apps/rcontact-app/src-tauri/tauri.conf.json` if you fork. The iPhone layout is a
list → card view with large buttons. `.MDB` import is desktop-only; get vaults
onto the phone with **Add Synced Vault** or **Restore from backup file…**. The auto-updater is compiled out of
iOS builds (updates arrive via TestFlight / the App Store).

### Browser preview

```bash
cd apps/rcontact-app
npm run dev      # http://localhost:1420 — made-up demo data, master password "demo"
```

### Local builds and the updater

`tauri.conf.json` has `bundle.createUpdaterArtifacts: true`, which makes
`tauri build` sign the update bundle and therefore need the private key. For a
local build without it:

```bash
npm run tauri build -- --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

`cargo test` and `tauri dev` never need the key.

## Releasing (maintainers)

Releases are built by GitHub Actions (`.github/workflows/release.yml`) for macOS
(Apple Silicon + Intel), Windows and Linux, together with standalone
`rcontact-import` binaries. (The sync server `rvault-sync-server` is released
separately from [rVaultSync](https://github.com/mjoconr/rVaultSync).)

### One-time: create the updater signing key

The auto-updater only installs updates signed by *your* key.

```bash
cd apps/rcontact-app
npm run tauri signer generate -- -w ~/.tauri/rcontact.key
```

This prints a **public key** and writes the **private key** to
`~/.tauri/rcontact.key` (protected by the password you enter). Then:

1. Paste the **public key** into `plugins.updater.pubkey` in
   `apps/rcontact-app/src-tauri/tauri.conf.json` and commit it.
2. In GitHub → *Settings → Secrets and variables → Actions*, add:
   - `TAURI_SIGNING_PRIVATE_KEY` — the **contents** of `~/.tauri/rcontact.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — the password you chose (omit it for
     a passwordless key)
3. Back up the private key somewhere safe. **If you lose it, installed copies can
   never auto-update again** (users would have to reinstall manually), and never
   commit it.

Without the secret the workflow still builds installers, just without
`latest.json`/update signatures.

### Cutting a release

1. Bump the version in **all three** places (keep them identical):
   `Cargo.toml` (`[workspace.package] version`), `apps/rcontact-app/package.json`,
   and `apps/rcontact-app/src-tauri/tauri.conf.json`.
2. Commit, then tag and push:
   ```bash
   git commit -am "Release v0.2.0"
   git tag v0.2.0
   git push origin main v0.2.0
   ```
   (or run the **Release** workflow by hand from the *Actions* tab and enter the tag).
3. The workflow builds the installers, `latest.json` and the CLI
   binaries into a draft release and publishes it automatically once every
   asset (including `SHA256SUMS.txt`) is attached.
   Running apps find the update through
   `https://github.com/mjoconr/rContact/releases/latest/download/latest.json`.

## Project layout

```
rContact/
├── Cargo.toml                    # workspace (default members = the 2 crates)
├── LICENSE
├── .github/workflows/            # ci.yml, release.yml
├── crates/
│   ├── rcontact-core/            # models, crypto, vault, search, note scanner, merge, sync, generator, TOTP
│   └── rcontact-import/          # METZPHO v800 importer + `rcontact-import` CLI
└── apps/rcontact-app/            # Tauri 2 app
    ├── src/                      # React + TypeScript UI (runs in a plain browser with demo data)
    └── src-tauri/                # Rust backend (Tauri commands → rcontact-core / rcontact-import)
```

## Roadmap

- Touch ID / Windows Hello prompts in front of Quick Unlock on desktop.
- Testing Quick Unlock on real macOS and Windows hardware.
- Changing the master password on one device doesn't yet update other devices'
  copies (they keep working with the old password until re-joined).
- Code-signing / notarisation of release builds.

## Code Signing Policy

Free code signing on Windows is provided by [SignPath.io](https://signpath.io/),
certificate by [SignPath Foundation](https://signpath.org/). Windows release
artifacts are built by GitHub Actions from this public repository and are signed
once the project is enrolled with SignPath Foundation.

| Role | Member |
| --- | --- |
| Committers | [`mjoconr`](https://github.com/mjoconr) (project maintainer) |
| Reviewers | [`mjoconr`](https://github.com/mjoconr) (project maintainer) |
| Approvers | [`mjoconr`](https://github.com/mjoconr) (project maintainer) |

See the [Privacy Policy](PRIVACY.md): rContact collects no data and sends nothing
anywhere unless you configure your own sync server or check for updates.

## Privacy

rContact is local-first and collects no telemetry. Read the full
[PRIVACY.md](PRIVACY.md).

## License

[MIT](LICENSE) © 2026 Mike O'Connor ([@mjoconr](https://github.com/mjoconr))
