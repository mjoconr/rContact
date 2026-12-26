# Syncing between devices

Sync is optional. Without it, everything stays on the device. With it, your devices share a vault through your own [rVaultSync](https://mjoconr.github.io/rVaultSync/) server. The server only stores encrypted data and never sees your master password or keys.

## Setting up the first device

1. Set up a sync server, or ask the person who runs it for the details. See the [rVaultSync manual](https://mjoconr.github.io/rVaultSync/).
2. Open the vault, go to **Settings → Sync**, enter the **sync server address** and **sync token**, and press **Save Sync Settings**.
3. Press **Sync** (the sync button in the top bar).

## Adding the vault on another device

The easy way:

1. On the first device, open **Settings → Sync → Pair iPhone / iPad (QR Code)**.
2. On the new device, on the unlock screen, choose **Connect to Existing Vault (QR / Setup Code)**.
3. Scan the QR code, or use **Paste Setup Code** (the first device has a **Copy Setup Code** button).
4. Type the vault's master password once.

The QR or setup code contains the server address, vault id and sync token, **never the master password**. Keep it private and close the window when done.

The manual way also works: **Add a synced vault by typing the details…**, with the server, token and **Vault ID** (shown in **Settings → Sync**).

On iPhone and iPad, **.MDB** import is not available; bring vaults onto the device with a synced vault.

## Creator tokens and shared vaults

A trusted device can save an optional **creator token** in **Settings → Shared**. The token is stored on this device only and is never shown again. With it, **Create Shared Vault** creates the vault locally, registers it on the server, and turns sync on in one step. You do not need to SSH into the server.

**Settings → Shared** lists linked shared vaults as cards. Each card shows the vault name, an Owner or Member badge, one status (**Unlocked**, **Needs re-unlock**, or **Missing on this device**), the Vault ID, and the token role with the sync server. Owners can open **Members** or **Invite**. **Unlink** stops showing that vault in this list.

The owner of a synced vault sees **Sharing & Members** from **Members** or **Invite** on the card:

- **Mint member invite** makes a one-time `rvault-join:v1:…` code. Copy it and send it privately. The code is shown once.
- Active member tokens and pending invites are listed by label, role and dates. Secrets are never listed.
- **Revoke** on a member removes that one client. Their device deletes its local copy of the shared vault.
- **Wipe shared vault for all clients** asks twice, then deletes the vault on the server. Every client that still syncs it removes its local copy.

To join, use **Join a shared vault with an invite…** on the unlock screen, or **Settings → Shared → Join with Invite**. Enter the server address, the invite code and the shared vault's master password. The vault is stored in rContact's private folder as a member vault. If another vault is already open, you can link the shared vault into it straight away.

See [Shared vaults: owner and member](vaults.md#shared-vaults-owner-and-member) for what a member can and cannot do.

## Invite codes

A sync server administrator can create an invite code (`rvault-invite:v1:…`). Install rContact, create a vault with your own master password, import your contacts, then open **Settings → Sync → Use an Invite Code**, paste the code (or tap **Scan QR** on iPhone) and press **Connect & Sync**. The master password is asked once more. Only a vault that has never synced can use an invite.

## When sync happens

Once sync is set up, rContact syncs automatically: shortly after unlocking, a few seconds after you save or delete a contact, and every 5 minutes while the vault is open. Background syncs never pop up errors; the toolbar shows "Synced 2m ago" or "Offline — will retry". The **Sync** button still syncs on demand.

While a vault is unlocked, changes made on another device usually appear within a second or two. Coming back to the app also syncs straight away.

When sync is set up, rContact also asks the server for this vault's status on unlock and during sync. That refreshes whether this device is the owner or a member, and notices if the token was revoked or the vault was wiped.

Syncing a vault also syncs every unlocked [linked vault](vaults.md#linking-a-shared-vault), each with its own sync settings. A contact someone else adds to a shared vault appears in your combined list after that sync. rVaultSync does not need a separate setting for this: the link is stored as ordinary encrypted records inside your own vault.

## Conflicts

Offline edits merge field by field, so a phone changed on the PC and a note changed on the iPhone are both kept. If the **same** field changed on both, the newer edit wins and the other version is kept as a "conflict copy" contact. If the same login changed on both, both passwords are kept as separate logins.

## Changing the master password

Changing the master password on one device does not yet update the other devices' copies. They keep working with the old password until they are joined again.
