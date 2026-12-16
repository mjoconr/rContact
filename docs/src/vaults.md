# Vaults: creating, opening and locking

A **vault** is one encrypted phone book. You can have several, for example Home and Office, and each has its own master password. Only one vault is open (unlocked) at a time.

## The unlock screen

When rContact starts, or after the vault locks, you see the unlock screen. It has:

- A **Vault** list to choose which vault to open.
- A **Master password** box and an unlock button.
- **Quick Unlock** or **Unlock with PIN**, if you have turned those on for this vault on this device.
- **+ New Vault**, **Connect to Existing Vault (QR / Setup Code)**, and on desktop **Import a .MDB database…**.

Type the master password and press **Enter** or the unlock button.

## Creating a vault

1. On the unlock screen press **+ New Vault** (or **+ New Vault** in the top bar once a vault is open).
2. Give the vault a name, for example "Family Phone Book".
3. Choose a master password of at least 8 characters and type it again. A phrase you will remember works well, for example three random words plus a number.
4. Press **Create Vault**.

## The last vault you opened

rContact remembers which vault you opened last and selects it by default on the unlock screen, both when the app starts and after locking. If that vault no longer exists, the first vault in the list is selected instead. Only the vault's id and location are remembered, never a password.

## Switching vaults

Use the vault menu in the top bar to pick another vault. Switching **locks** the current vault and takes you to the unlock screen with the vault you picked already selected. Enter its master password to open it.

## Locking

- Press the **lock** button in the top bar to lock the vault now.
- By default a vault unlocks once per app launch and locks when a new local calendar day starts. You can instead have it lock after 1–240 minutes of inactivity: **Settings → Vault lock & saved passwords**.
- After locking you come back to the same vault on the unlock screen.

While locked, nothing in the vault can be read.

## Quick Unlock and the app PIN (optional)

Both are off by default and set per vault, per device, in **Settings** (**Security — Face ID & PIN** on iPhone).

- **Quick Unlock** keeps the vault's key in your device's secure storage (such as the macOS Keychain, Windows Credential Manager or the iPhone Keychain), so the unlock screen offers a **Quick Unlock** button. On iPhone it asks for Face ID or the device passcode first. The master password always still works.
- **App PIN** is an optional 4–12 digit PIN just for rContact. Five wrong PINs remove it, and the master password is then needed.

Changing the master password turns off Quick Unlock and the PIN on that device. Anyone who can sign in to your computer account could use Quick Unlock, so only turn it on for a device that is yours alone.

## Changing the master password

**Settings → Change master password**: enter the current password, then the new one twice.

## Deleting a vault from this device

**Settings → Delete Vault from This Device…** removes the vault file from this device.
