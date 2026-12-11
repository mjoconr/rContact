# rContact

**A friendly, encrypted address book and password keeper for Windows, macOS, Linux and iPhone.**

rContact started as a modern replacement for **METZ Phones Pro v8.00** — the
classic Windows contact manager — and doubles as a simple, secure password
keeper. It keeps the familiar layout (vault picker, A–Z strip, contact list,
card view) and adds strong encryption, a Logins tab, and optional self-hosted
sync between your devices.

[![CI](https://github.com/mjoconr/rContact/actions/workflows/ci.yml/badge.svg)](https://github.com/mjoconr/rContact/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

## Contents

- [Features](#features)
- [Security model](#security-model)
- [Install](#install)
- [Importing a METZ Phones Pro database](#importing-a-metz-phones-pro-database)
- [Everyday features](#everyday-features)
- [Using sync between devices](#using-sync-between-devices)
- [Self-hosting the sync server](#self-hosting-the-sync-server)
- [Proxmox LXC deployment with automatic updates](#proxmox-lxc-deployment-with-automatic-updates)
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
| In memory | Decrypted only while unlocked; keys and decrypted contacts are zeroized on lock. Auto-lock after 10 minutes idle in the UI, enforced again by the Rust backend (11 minutes) even if the window stops responding. Locking also wipes a copied password still on the clipboard. |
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

**Requirement:** [`mdbtools`](https://github.com/mdbtools/mdbtools) (`mdb-export`) must be installed.

| OS | Install |
|---|---|
| macOS | `brew install mdbtools` |
| Debian / Ubuntu | `sudo apt install mdbtools` |
| Windows | Install via MSYS2 (`pacman -S mingw-w64-x86_64-mdbtools`), put `mdb-export.exe` on `PATH` or set `RCONTACT_MDB_EXPORT` to its full path. |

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
file wherever you choose (a USB stick, another disk). It is still fully
encrypted and opens with the same master password.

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

Once sync is set up, rContact syncs **automatically**: shortly after unlocking,
a few seconds after you save or delete a contact, and every 5 minutes while the
vault is open. Background syncs never pop up errors — the toolbar just shows
"Synced 2m ago" or "Offline — will retry". The **⟳ Sync** button still syncs
on demand.

**Conflicts.** Offline edits merge field by field (phone changed on the PC +
note changed on the iPhone → both kept). If the *same* field changed on both,
the newer edit wins and the other version is kept as a "conflict copy" contact.
If the same login changed on both, both passwords are kept as separate logins —
a password is never silently dropped.

## Self-hosting the sync server

`rcontact-sync-server` is a single small binary (Axum + SQLite). It stores only
encrypted envelopes, so even a compromised server cannot read your data. It
must be served over **HTTPS** — the app refuses plain `http://` except for
`localhost`, private LAN IP addresses (`10.x`, `172.16–31.x`, `192.168.x`,
IPv6 `fd…`), `*.local` names and Tailscale (`100.64–127.x`) addresses. Host
names that merely *start* with those numbers are rejected, as are URLs with a
`user:password@` part. The server limits a push to 64 MiB / 50 000 records
(4 MiB per record) and keeps its database file owner-only (`0600`).

### What you need

- A small Linux VM or VPS (1 vCPU / 512 MB RAM is plenty; any x86_64 or arm64 box).
- A DNS name pointing at it, e.g. `sync.example.com`, with ports 80 and 443 open.
- [Caddy](https://caddyserver.com/docs/install) for automatic HTTPS.

### 1. Install the binary

Download `rcontact-tools-vX.Y.Z-linux-x86_64.tar.gz` (or the plain
`rcontact-sync-server-linux-x86_64` binary — checksums are in `SHA256SUMS.txt`)
from the Releases page, or `cargo build --release -p rcontact-sync-server`, then:

```bash
tar xzf rcontact-tools-*-linux-x86_64.tar.gz
sudo install -m 0755 rcontact-tools-*/rcontact-sync-server /usr/local/bin/
sudo useradd --system --home /var/lib/rcontact --create-home --shell /usr/sbin/nologin rcontact
sudo install -d -m 0750 -o rcontact -g rcontact /var/lib/rcontact
sudo install -d -m 0750 /etc/rcontact
```

### 2. Configure

```bash
sudo tee /etc/rcontact/sync.env >/dev/null <<EOF
RCONTACT_SYNC_DB=/var/lib/rcontact/sync.sqlite
RCONTACT_SYNC_BIND=127.0.0.1:8787
EOF
sudo chmod 600 /etc/rcontact/sync.env
```

Every request needs a Bearer token that is valid **for that vault**. Tokens are
issued over SSH with the server's own admin commands ([step 5](#5-manage-vaults-and-tokens-over-ssh))
and stored in the server database only as SHA-256 digests.

Legacy / fallback: tokens can still be put in `sync.env` — per vault with
`RCONTACT_SYNC_TOKENS=<vault_id_1>=$(openssl rand -hex 32),<vault_id_2>=…`, or
one token for every vault with `RCONTACT_SYNC_TOKEN=$(openssl rand -hex 32)`
(at least 16 characters). Env tokens need a service restart to change; database
tokens don't. Both kinds work side by side.

### 3. systemd service

A hardened unit file is in [`deploy/systemd/rcontact-sync-server.service`](deploy/systemd/rcontact-sync-server.service)
(dedicated `rcontact` user, `ProtectSystem=strict`, writes only to `/var/lib/rcontact`,
reads its settings from `/etc/rcontact/sync.env`):

```bash
sudo install -m 0644 deploy/systemd/rcontact-sync-server.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rcontact-sync-server
curl -s http://127.0.0.1:8787/health          # → {"status":"ok",...}
journalctl -u rcontact-sync-server -f
```

### 4. HTTPS with Caddy

`/etc/caddy/Caddyfile` (also in [`deploy/systemd/Caddyfile`](deploy/systemd/Caddyfile)):

```
sync.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

```bash
sudo systemctl reload caddy
curl -s https://sync.example.com/health
```

Caddy obtains and renews the Let's Encrypt certificate automatically. In the
app, use `https://sync.example.com` as the server address.

### 5. Manage vaults and tokens over SSH

There is **no web admin interface** — administration only happens in a shell on
the server (SSH / `pct enter`). Run the admin commands as the service user so
the database keeps its `0600` `rcontact` ownership. They find the database via
`--db`, `RCONTACT_SYNC_DB`, `/etc/rcontact/sync.env` (when readable) or
`/var/lib/rcontact/sync.sqlite`, and refuse to create a new one (start the
service once first). Every change applies to the **running** server's next
request — no restart needed.

```bash
# Interactive terminal UI: vaults (records, size, last sync, tokens) and their tokens.
#   n new token · a new vault+token · r rotate · x revoke · d delete vault · R refresh · q quit
sudo -u rcontact rcontact-sync-server admin

# Issue a token for a vault (Vault ID: in the app under Settings → Sync).
# The token is printed ONCE on stdout — copy it into the app.
sudo -u rcontact rcontact-sync-server token create <vault_id> --label "Laptop"

sudo -u rcontact rcontact-sync-server token list [--vault <vault_id>]
sudo -u rcontact rcontact-sync-server token rotate <vault_id>   # revoke all + issue a new one
sudo -u rcontact rcontact-sync-server token revoke <token_id>   # ids from `token list`

sudo -u rcontact rcontact-sync-server vault list
sudo -u rcontact rcontact-sync-server vault delete <vault_id> --yes   # records + tokens
```

A token only ever unlocks the vault it was issued for. Vault contents stay
encrypted with the vault's master password — the server never sees them.

### API

`GET /health`, `GET /v1/vaults/{vault_id}/pull?since={seq}`,
`POST /v1/vaults/{vault_id}/push` (Bearer token). The server keeps only the
latest encrypted version of each record and rejects stale pushes (HTTP 409) so
clients pull, merge and retry.

### Backups & upgrades

Back up `/var/lib/rcontact/sync.sqlite` (it is encrypted data). To upgrade by
hand, replace `/usr/local/bin/rcontact-sync-server` and run
`sudo systemctl restart rcontact-sync-server` — or let the
[automatic updater](#proxmox-lxc-deployment-with-automatic-updates) do it.

## Proxmox LXC deployment with automatic updates

The sync server is tiny, so an unprivileged Proxmox LXC container is ideal.

1. **Create the container** (Proxmox UI → *Create CT*): Debian 12 template,
   *Unprivileged container* ticked, 1 core, 512 MB RAM, 4 GB disk, a static IP
   or DHCP reservation. No special features (nesting etc.) are needed.
2. **Inside the container** (`pct enter <id>`):
   ```bash
   apt update && apt install -y curl ca-certificates jq caddy
   ```
   then fetch the `deploy/systemd/` files (`git clone https://github.com/mjoconr/rContact.git`
   or download them from GitHub) and follow [steps 1–5 above](#1-install-the-binary) to install the binary,
   config, the systemd unit and the Caddyfile, then issue per-vault tokens. (If the container is only reached
   over Tailscale or your LAN you can skip Caddy — the app accepts plain `http://`
   for `localhost`, LAN and Tailscale `100.64–127.x` addresses.)
3. **Turn on automatic updates** — a daily timer checks
   `https://api.github.com/repos/mjoconr/rContact/releases/latest`, downloads
   `rcontact-sync-server-linux-x86_64` and `SHA256SUMS.txt`, verifies the
   checksum, swaps the binary atomically, restarts the service and checks
   `http://127.0.0.1:8787/health`. **If the health check fails it automatically
   rolls back** to the previous binary.
   ```bash
   sudo install -m 0755 deploy/systemd/rcontact-sync-update.sh /usr/local/sbin/
   sudo install -m 0644 deploy/systemd/rcontact-sync-update.service \
                        deploy/systemd/rcontact-sync-update.timer /etc/systemd/system/
   sudo systemctl daemon-reload
   sudo systemctl enable --now rcontact-sync-update.timer

   sudo /usr/local/sbin/rcontact-sync-update.sh --dry-run   # check without installing
   sudo systemctl start rcontact-sync-update.service        # update now
   journalctl -u rcontact-sync-update                       # what happened
   ```
   The timer runs daily with a random delay of up to 2 hours. It only installs
   published (non-draft) releases. Take a Proxmox snapshot or back up
   `/var/lib/rcontact` before major version jumps.

## Building from source

Common requirements:

- **Rust** stable ≥ 1.89 — <https://rustup.rs>
- **Node.js** 20+ and npm
- Tauri prerequisites for your OS — <https://v2.tauri.app/start/prerequisites/>

```bash
git clone https://github.com/mjoconr/rContact.git
cd rContact

cargo test                                   # core + importer + sync server (no GUI libraries needed)
cd apps/rcontact-app && npm ci && npm run build && cd ../..
cargo test --workspace                       # also builds/tests the Tauri backend
```

`cargo build` / `cargo test` at the repo root only touch the three pure-Rust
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

Set your Apple Team in Xcode (*Signing & Capabilities*) or via
`bundle.iOS.developmentTeam` in `tauri.conf.json`. The bundle identifier
(`io.github.mjoconr.rcontact`) must be one you own — change `identifier` in
`apps/rcontact-app/src-tauri/tauri.conf.json` if you fork. The iPhone layout is a
list → card view with large buttons. `.MDB` import is desktop-only; get vaults
onto the phone with **Add Synced Vault**. The auto-updater is compiled out of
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
`rcontact-sync-server` and `rcontact-import` binaries.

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
3. The workflow builds the installers, `latest.json` and the CLI/server
   binaries into a draft release and publishes it automatically once every
   asset (including `SHA256SUMS.txt`) is attached.
   Running apps find the update through
   `https://github.com/mjoconr/rContact/releases/latest/download/latest.json`.

## Project layout

```
rContact/
├── Cargo.toml                    # workspace (default members = the 3 crates)
├── LICENSE
├── .github/workflows/            # ci.yml, release.yml
├── deploy/systemd/               # sync-server unit, Caddyfile, verified auto-updater + timer
├── crates/
│   ├── rcontact-core/            # models, crypto, vault, search, note scanner, merge, sync, generator, TOTP
│   ├── rcontact-import/          # METZPHO v800 importer + `rcontact-import` CLI
│   └── rcontact-sync-server/     # `rcontact-sync-server` (Axum + SQLite)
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
