# Vaults: creating, opening and locking

A **vault** is one encrypted phone book. You can have several, for example Home and Office, and each has its own master password. Only one vault is open (unlocked) at a time. That is lock-on-switch: picking another vault locks the one that is open, including any shared vaults linked to it.

With a vault open, **Settings** has the tabs **General**, **Sync**, **Shared**, **Security**, **Backup & Import** (**Backup** on iPhone and iPad), **Vaults**, and **About**.

## The unlock screen

When rContact starts, or after the vault locks, you see the unlock screen. It has:

- A **Vault** list to choose which vault to open.
- A **Master password** box and an unlock button.
- **Quick Unlock** or **Unlock with PIN**, if you have turned those on for this vault on this device.
- **+ New Vault**, **Connect to Existing Vault (QR / Setup Code)**, and on desktop **Import a .MDB database…**.
- On desktop **Open an existing vault file…**, and **Manage vaults…** once you have a vault.

Type the master password and press **Enter** or the unlock button.

## Creating a vault

1. On the unlock screen press **+ New Vault** (or pick **＋ New Vault…** in the vault menu in the top bar once a vault is open).
2. Give the vault a name, for example "Family Phone Book".
3. Choose a master password of at least 8 characters and type it again. A phrase you will remember works well, for example three random words plus a number.
4. Press **Create Vault**.

## The last vault you opened

rContact remembers which vault you opened last and selects it by default on the unlock screen, both when the app starts and after locking. If that vault was deleted or removed from the list, the vault you opened before it (or the first vault in the list) is selected instead. Only the vault's id, name and location are remembered, never a password.

## Switching vaults

The vault menu in the top bar lists your vaults (the open one is ticked), then:

- **＋ New Vault…** creates a new vault.
- **📂 Open Existing Vault…** (desktop only) adds a `.vault` file from anywhere on your computer, such as a backup or a vault on another drive, and switches to it.
- **Manage Vaults…** opens the vault list described below.

Picking another vault **locks** the current vault and takes you to the unlock screen with the vault you picked already selected. Enter its master password to open it. Linked shared vaults lock with the vault you left, and the newly opened vault unlocks its own linked vaults. Each vault keeps its own [sync](sync.md) settings, so only the vault that is open (and the shared vaults linked to it) syncs.

## Managing vaults

**Manage Vaults** is in the vault menu, on the unlock screen (**Manage vaults…**) and in **Settings → Vaults** (heading **Vaults on this device**). For each vault it shows the name and when it was last opened on this device. On a computer it also shows where the file is. On iPhone, iPad and Android the vaults stay in the app's private storage, so those file paths are not shown. Each vault has these buttons:

- **Switch** (or **Select** on the unlock screen) opens that vault.
- **Rename** changes the name. Renaming the **open** vault changes the vault's own name, and the new name syncs to your other devices. Renaming any other vault only changes the name shown on this device.
- **Remove…** takes the vault off the list. **The file is not deleted.** A vault in rContact's own folder moves to **Removed from the list**, where **Show Again** brings it back. A vault added from elsewhere is simply forgotten; add it again with **Open Existing Vault…**.

## Shared vaults: owner and member

A vault created on the sync server with a **creator token** has an **owner**. People who join with a member invite (`rvault-join:v1:…`) are **members**. Existing vaults that were never given a role stay owners, so older files keep working as before.

Member vaults stay in rContact's private vault folder. The file path is hidden in Manage Vaults, including on a computer. A member can add and edit contacts in the shared vault, and can move contacts *into* it. A member cannot:

- bulk-export contacts (JSON, CSV or vCard), including contacts that live in a linked member vault when exporting from a Personal vault;
- save a backup or copy of the member vault;
- move or copy contacts *out* of the member vault into another vault.

If the owner revokes a member, or wipes the shared vault, rContact deletes that vault's local file (and its unlock shortcuts) as soon as it sees the revoke or wipe. A mistyped token or a network error does **not** delete anything.

## Linking a shared vault

If several people share a vault, for example a **Company Vault**, you can **link** it to the vault you have open. Its contacts then appear in your contact list, mixed in with your own, and each shared contact shows a small badge with the linked vault's name.

1. Open your own vault.
2. Open **Settings → Shared** (or **Manage Vaults**). Linking is not on **Settings → Vaults**.
3. Under **Linked shared vaults**, use **Link a vault already on this device** (in Manage Vaults the list is labelled **Link a vault**), pick the other vault, and type **That vault's master password** once.
4. Press **Link vault**.

rContact checks the password, then stores the linked vault's key **encrypted** inside your vault. Your vault's own key is never given to the linked vault. The link (which vault, its name, and the wrapped key) syncs with your vault, so your other devices pick it up too. Each device still needs the linked vault's file (or a synced copy of it) before those contacts can open.

A vault cannot be linked to itself, and rContact refuses a link that would make a loop.

**Unlink** stops showing the shared contacts in this list. Neither vault is deleted, and no contacts are removed.

When you unlock your vault, linked vaults on this device unlock with it. If a linked vault is missing on this device, or its password no longer opens it, your vault still opens. A notice explains the problem and offers **Re-enter password** (when the password is needed) or **Unlink**. **Settings → Shared** shows one status per linked vault: **Unlocked**, **Needs re-unlock**, or **Missing on this device**. On a card that is not unlocked, **Re-enter password…** asks for that vault's master password, then **Unlock linked vault**. Locking or switching vaults locks the linked vaults as well.

Walkthroughs for creating a shared vault, inviting someone, and joining with an invite are in [Syncing between devices](sync.md#settings--shared).

## Locking

- Press the **lock** button in the top bar to lock the vault now.
- By default a vault unlocks once per app launch and locks when a new local calendar day starts. You can instead have it lock after 1–240 minutes of inactivity: **Settings → General → Vault lock & saved passwords**.
- After locking you come back to the same vault on the unlock screen.

While locked, nothing in the vault can be read.

## Closing the window (desktop)

On Windows, macOS and Linux, the window close button hides rContact and leaves it running. The vault stays subject to the same auto-lock rules while the window is hidden.

- **Windows and Linux:** a tray icon stays visible. Left-click it to show the window, or use **Show** / **Quit** in its menu. On some Linux desktops the tray does not report left clicks; use **Show** in the menu. Starting rContact again also brings the hidden window back.
- **macOS:** there is no menu-bar icon. Click the Dock icon to show the window again. Starting rContact again also brings the hidden window back.
- **Quit for real:** **File → Exit** (**Ctrl+Q**) on Windows and Linux, or tray **Quit**. On macOS use **Quit rContact**, **Cmd+Q**, or **Quit** on the Dock icon.

## Quick Unlock and the app PIN (optional)

Both are off by default and set per vault, per device, in **Settings → Security**.

- **Quick Unlock** keeps the vault's key in your device's secure storage (such as the macOS Keychain, Windows Credential Manager or the iPhone Keychain), so the unlock screen offers a **Quick Unlock** button. On iPhone it asks for Face ID or the device passcode first. The master password always still works.
- **App PIN** is an optional 4–12 digit PIN just for rContact. Five wrong PINs remove it, and the master password is then needed.

Changing the master password turns off Quick Unlock and the PIN on that device. Anyone who can sign in to your computer account could use Quick Unlock, so only turn it on for a device that is yours alone.

## Changing the master password

**Settings → Security → Change master password**: enter the current password, then the new one twice.

## Deleting a vault from this device

**Settings → Vaults → Delete Vault from This Device…** removes the open vault's file from this device, together with its Quick Unlock and PIN. You are asked to confirm three times, including your master password. If the vault is synced, the copy on the server and on your other devices is not touched. To only hide a vault without deleting anything, use **Remove…** in Manage Vaults instead.
