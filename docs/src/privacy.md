# Privacy

rContact is local-first and collects no telemetry, analytics or crash reports. There are no accounts, no advertising and no trackers.

The only network connections it makes are started or configured by you:

- **Self-hosted sync**, only if you set up a sync server. Only encrypted data and minimal sync details go to *your own* [rVaultSync](https://github.com/mjoconr/rVaultSync) server.
- **Desktop update checks** from GitHub Releases.
- **Address lookup**, only when you press **Look up** and then **Search** in an address. Only the text in the search bar is sent to OpenStreetMap's Nominatim service. Nothing is sent while you type. You can hide it in **Settings → General → Address lookup**.

The full policy is in [PRIVACY.md](https://github.com/mjoconr/rContact/blob/main/PRIVACY.md).

## How your data is protected

- Your master password is turned into a key with **Argon2id**, and every record is encrypted with **XChaCha20-Poly1305**.
- Everything is encrypted: names, companies, addresses, phones, notes, logins, and the vault name.
- The vault file on disk holds only encrypted data.
- Data is decrypted only while the vault is unlocked.
- Linking a shared vault stores that vault's data key wrapped with your vault's key. The wrapped key is encrypted like every other record. The linked vault never receives your vault's key.
- rContact is a personal project and has not had an independent security audit.
