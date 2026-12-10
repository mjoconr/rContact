# Privacy Policy

_Last updated: 2026-12-11_

rContact is a **local-first** application. All of your contacts, notes, TOTP
secrets and logins are stored in encrypted vault files on your own device.

## What rContact does not do

rContact does **not** collect, transmit, sell or share any personal data, usage
analytics, crash reports or telemetry. There are no accounts, no advertising and
no third-party trackers.

## Optional network connections

The only network connections rContact makes are started or configured by you:

- **Self-hosted sync.** Only if you configure a sync server URL, encrypted
  ciphertext blobs and minimal sync metadata (record IDs, timestamps and sizes)
  are sent to *your own* server. Your master password and decryption keys never
  leave your device. The pairing QR code / setup code contains the sync server
  URL, vault ID, vault name and sync token, never your master password.
- **Desktop update checks.** Only when you check for updates on desktop, the app
  fetches `latest.json` (and, if you choose to install, the signed update) from
  GitHub Releases at `github.com/mjoconr/rContact`. GitHub may log standard
  request information under its own privacy policy.

## Your data

Because everything is stored locally (and on a server you control, if you enable
sync), you are in control of your data: back it up, move it or delete it by
managing your vault files.

## Contact

Questions or concerns: <https://github.com/mjoconr/rContact/issues>
