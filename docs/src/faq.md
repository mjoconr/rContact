# FAQ and troubleshooting

## I forgot the master password

There is no password recovery. Nobody can recover the vault without its master password. If you have a backup, it uses the same password. Keep the password written down somewhere safe, for example on the [Emergency Sheet](import-backup.md#emergency-sheet).

## The unlock screen shows a different vault than I expected

rContact selects the vault you opened last. If that vault was removed or moved, it selects the first vault in the list. Pick the vault you want from the **Vault** list.

## A linked vault's contacts are missing

Your vault still opens. If the shared vault is not on this device yet, add it (sync it, or open its file), then unlock again. If its master password changed, use **Re-enter password** on the notice or on **Settings → Shared**, or **Unlink** if you no longer want it in this list. See [Linking a shared vault](vaults.md#linking-a-shared-vault).

## Quick search doesn't jump while I type

That is intended. Type the letters, then press **Enter** to jump. See [Quick search](contact-list.md#quick-search-click-type-enter-desktop).

## Quick search finds nothing (letters turn red)

The quick search matches the **start** of the company or name. Try fewer letters, or use the search box at the top, which finds text anywhere, including in notes. Also check which column you clicked: clicking the Company column searches companies, and clicking Last or First searches names.

## Typing goes into the search box at the top

Typing starts the full search when the keyboard is not on the list. Click a row in the list first to use the quick search.

## The list is not in alphabetical order by last name

The list is sorted by **company** name. Contacts without a company are sorted by last name.

## Contacts I deleted

Deleted contacts go to **Recently Deleted** and can be restored for 30 days.

## A shared vault disappeared from this device

If the owner revoked your access or wiped the shared vault, rContact deletes the local copy and explains why. A wrong token or a network problem does not delete a vault. Ask the owner for a new invite if you still need access.

## Sync says "Offline — will retry"

The device can't reach the sync server. Check your internet or network connection and the server address in **Settings → Sync**. rContact tries again by itself. The server must use HTTPS, except on localhost, your local network or Tailscale.

## Sync fails after I changed the master password

Changing the master password on one device does not yet update other devices. They keep using the old password until the vault is joined again on them.

## Windows shows "unknown publisher"

The Windows installers are currently unsigned. Choose **More info → Run anyway**.

## Closing the window did not quit rContact

On a computer, closing the window hides rContact and leaves it running so auto-lock and background sync can continue. Starting rContact again brings that window back. On Windows and Linux, you can also use the tray icon (**Show**, or a left click where the desktop supports it). On macOS there is no menu-bar icon; click the Dock icon. Quit from **File → Exit** (**Ctrl+Q**) or tray **Quit** on Windows and Linux, or from macOS **Quit** / **Cmd+Q** / the Dock's **Quit**. On Linux the tray needs an AppIndicator library (for example `libayatana-appindicator3`); if the icon is missing, **Show** is unavailable until that library is installed.

## Import doesn't see my METZ database

Close METZ Phones Pro first. Import is available on desktop only.

## Where can I report a problem?

[github.com/mjoconr/rContact/issues](https://github.com/mjoconr/rContact/issues). Please don't include real contacts or passwords.
