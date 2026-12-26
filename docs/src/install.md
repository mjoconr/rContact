# Installing rContact

## iPhone and iPad

Install rContact from the App Store:
[apps.apple.com/au/app/rcontact/id6846189090](https://apps.apple.com/au/app/rcontact/id6846189090)

Updates for the iPhone and iPad app come through the App Store (or TestFlight for testers).

## Windows, macOS and Linux

Download the installer for your system from the
[**Releases page**](https://github.com/mjoconr/rContact/releases/latest):

| System | Download |
|---|---|
| **Windows** 10/11 | `rContact_x.y.z_x64-setup.exe` (installer, recommended) or `rContact_x.y.z_x64_en-US.msi` |
| **macOS** (Apple Silicon, M1 and later) | `rContact_x.y.z_aarch64.dmg` |
| **macOS** (Intel) | `rContact_x.y.z_x64.dmg` |
| **Linux** | `.AppImage` (any distribution), `.deb` (Debian/Ubuntu) or `.rpm` |

The macOS installers are signed and notarized by Apple. The Windows installers are currently unsigned, so Windows SmartScreen may say "unknown publisher". Choose **More info → Run anyway**.

## Android

An Android build exists and is produced by the project's release workflow as a signed app bundle for Google Play. It is not attached to the GitHub Releases page. See the [Android build notes](https://github.com/mjoconr/rContact/blob/main/docs/ANDROID_BUILD.md) if you build it yourself.

## Closing and quitting (desktop)

Closing the rContact window hides it; the app keeps running in the background. Auto-lock still applies. Starting rContact again brings the hidden window back instead of opening a second copy. On Windows and Linux a tray icon can show the window or quit, and **File → Exit** / **Ctrl+Q** quits. On macOS there is no menu-bar icon: click the Dock icon to show the window, and use **Quit**, **Cmd+Q**, or the Dock's **Quit** to exit. See [Closing the window](vaults.md#closing-the-window-desktop).

## Automatic updates (desktop)

On desktop, rContact quietly checks GitHub Releases shortly after it starts. When a newer version exists, a notice **"rContact vX.Y.Z is available"** appears with **Update & Restart** and **Dismiss** buttons. You can also use **Settings → About → Check for Updates** at any time. Updates are checked against a signature before they are installed. If you are offline, the check does nothing.

## Where your vaults live

Each vault is a single `.vault` file:

| System | Vault folder |
|---|---|
| macOS | `~/Library/Application Support/io.github.mjoconr.rcontact/vaults/` |
| Windows | `%APPDATA%\io.github.mjoconr.rcontact\vaults\` |
| Linux | `~/.local/share/io.github.mjoconr.rcontact/vaults/` |

Back this folder up like any other important file. Copies are safe to store anywhere because they are encrypted.
