# Syncing between devices

Sync is optional. Without it, everything stays on the device. With it, your devices share a vault through a self-hosted [rVaultSync](https://github.com/mjoconr/rVaultSync) server.

rContact encrypts every record on the device before it is sent. The server only stores scrambled data. It never sees your master password, vault keys, or contacts.

Server setup lives in the rVaultSync project: [github.com/mjoconr/rVaultSync](https://github.com/mjoconr/rVaultSync) (published manual: [mjoconr.github.io/rVaultSync](https://mjoconr.github.io/rVaultSync/)). This page covers only what you do in rContact.

The server can be reached in either of these ways:

- Through **your own domain**, for example `https://sync.example.com`.
- Through rVaultSync's optional **OpenTunnel reverse tunnel**, which gives a machine with no public IP an `https://` address. The person who runs the server turns that on and gives you the URL.

Open **Settings** with the gear in the top bar. The window has these tabs: **General**, **Sync**, **Shared**, **Security**, **Backup & Import** (on iPhone and iPad the tab is **Backup**), **Vaults**, and **About**. Sync for the vault you have open is on **Sync**. Shared vaults are on **Shared**. Switching vaults is on **Vaults**.

## What you need from the server

Whoever runs rVaultSync gives you some of these, depending on how you connect:

| Value | Where it comes from | Where you paste it |
|---|---|---|
| **Sync server address** | The public `https://` URL of the server (your domain, or the OpenTunnel URL) | **Settings → Sync**, or the join forms |
| **Sync token** | A token the server admin created for **this** vault. It is shown once on the server | **Settings → Sync → Sync token** |
| **Vault ID** | Created with the vault. Shown in **Settings → Sync**. You do not type it when you first set up sync on this device | Needed only when you add the same vault on another device by typing the details |
| Admin **invite code** (`rvault-invite:v1:…`) | The server admin, for a vault that has never synced | **Settings → Sync → Use an Invite Code** |
| **Creator token** | The server admin, for a trusted device that will create shared vaults | **Settings → Shared → Creator token** |
| Member **invite code** (`rvault-join:v1:…`) | The owner of a shared vault | **Join with Invite**, or **Join a shared vault with an invite…** on the unlock screen |

Treat tokens and invite codes like passwords. They never include the master password. Anyone who has a token can sync that vault's encrypted data.

The server address must use `https://`. Plain `http://` is accepted only for localhost, your local network, or Tailscale.

## Settings → Sync

Open the vault, then **Settings → Sync**. The heading is **Sync**. The hint says everything is encrypted on this device before it is sent.

### Sync server address

Type the URL you were given, for example `https://sync.example.com`. A trailing slash is fine; rContact drops it.

### Sync token

Paste the token for this vault. Use **Paste** beside the field if you copied it. After a token is saved, the field is labelled **Sync token (leave empty to keep current)** and the saved token is never shown again. Leave it empty when you only change the server address.

Press **Save Sync Settings**. rContact checks the address and token format, stores them with this vault, and shows **Sync settings saved.** Saving does not by itself download or upload contacts. Press the **Sync** button in the top bar, or wait for the automatic sync described below.

If the vault has never synced, **Use an Invite Code** appears above **Or configure manually**. After sync is on, that invite card is hidden.

**Vault ID (needed to add this vault on another device)** is shown read-only. Copy it if you will add this vault on another device by typing the details. The Vault ID is not a password.

### Use an Invite Code

A sync server administrator can create a one-step invite (`rvault-invite:v1:…`). That code already contains the server address, a new Vault ID, and a token. It never contains a master password.

1. Install rContact and create a vault with your own master password (or import your contacts into a new vault).
2. Open **Settings → Sync → Use an Invite Code**.
3. Paste the **Invite code**, or on iPhone and iPad tap **Scan QR**.
4. Type **Master password (to connect this vault)**. The password stays on this device. It is needed once so the vault can be re-locked for the new sync vault.
5. Press **Connect & Sync**.

Only a vault that has never synced can use an admin invite. On success rContact shows that it connected, how many contacts were pushed, and that the Vault ID was updated. If the first sync cannot finish, it says so and retries automatically.

### Pair another device

Pairing copies this vault's server address, Vault ID, and sync token to another device. The master password is never in the QR code or setup code.

On the device that already has the vault:

1. Save the sync server address and token first. Until a token is saved, **Pair iPhone / iPad (QR Code)** stays disabled, and the hint says to save those first.
2. Press **Pair iPhone / iPad (QR Code)**. The window title is the same. It shows a QR code, the vault name, the sync server, and a hidden access token.
3. The warning says the code contains the sync server address and access token, never the master password. Close the window when you are done.
4. If the other device has no camera, press **Copy Setup Code**. The code is wiped from the clipboard after a minute.

On the new device, on the unlock screen:

1. Press **Connect to Existing Vault (QR / Setup Code)**.
2. On iPhone and iPad, tap **Scan Setup QR**. On any device, paste the setup code and press **Continue**.
3. Check the vault name and sync server. Type a **Name on this device** if you want, then the **Master password**.
4. Press **Connect & Unlock**. rContact downloads the vault still encrypted and opens it with that password.

The unlock screen also offers **Enter details manually**, which opens **Add a synced vault to this device**.

If this vault is already on the device and you only need to refresh its sync settings, open **Settings → Sync** and press **Scan or Paste Setup Code** (iPhone and iPad) or **Paste Setup Code** (computer). That replaces the server address and token of the open vault. It only works for the same vault. Then press **Use These Sync Settings**.

### Add a synced vault by typing the details

On the unlock screen, press **Add a synced vault by typing the details…**. Copy these from **Settings → Sync** on a device that already has the vault:

1. **Sync server address**
2. **Sync token**
3. **Vault ID**
4. **Name on this device** (optional)
5. **Master password**

Press **Add Vault**. If that Vault ID is already on this device, rContact tells you to pick it from the vault list instead.

On iPhone and iPad, `.MDB` import is not available. Bring vaults onto the device with a synced vault.

## Settings → Shared

**Shared** is for vaults you share with other people. Shared vaults keep their own master password and sync token. After the first link, the vault you have open unlocks them automatically on this device. Contacts from a linked vault appear in this vault's list.

Only one main vault is open at a time. Switching vaults locks the current vault (and its linked vaults) and asks for the other vault's master password. See [Vaults](vaults.md).

### Linked shared vault cards

**Linked shared vaults** lists cards.

If the open vault is a synced **owner** vault, the first card is this vault: its name, an **Owner** badge, **Unlocked**, **This vault · sharing is managed here**, the Vault ID, and **Members** and **Invite**.

Each linked vault card shows:

- The vault name
- An **Owner** or **Member** badge, once the vault is unlocked
- One status: **Unlocked**, **Needs re-unlock**, or **Missing on this device**
- The token line, for example **Token: Member · sync.example.com**, or **Token: — · unlock to see the server** while it is locked, or **Token: none · no sync server**
- **Vault ID …**
- How many contacts are in that vault, when it is unlocked
- **Members** and **Invite**, if you are the owner of that linked vault and it is unlocked
- **Re-enter password…** when the status is not **Unlocked**
- **Unlink**, which stops showing that vault in this list. Neither vault is deleted.

If nothing is linked yet: **No shared vaults are linked to this vault yet.**

If a vault is already on this device, **Link a vault already on this device** lets you pick it, type **That vault's master password**, and press **Link vault**. See [Linking a shared vault](vaults.md#linking-a-shared-vault).

If the open vault is a member vault, the hint says bulk export, backup, and moving contacts out are turned off.

### Creator token

A **creator token** lets this trusted device create a new shared vault on the server in one step. The token is stored on this device only and is never shown again. The server admin creates it; rContact does not invent it.

1. Open **Settings → Shared**.
2. Under **Create or join**, enter **Sync server address**.
3. Paste **Creator token**. If one is already saved, the field is **Creator token (leave empty to keep current)**.
4. Press **Save Creator Token**. The message is **Creator token saved on this device.**
5. **Remove Creator Token** deletes it from this device only. Vaults you already created keep working.

### Walkthrough: create a shared vault and invite someone

1. Save a creator token as above.
2. Press **Create Shared Vault**. The form **Create shared vault on server** appears. If no creator token is saved, the hint asks you to save one first.
3. Enter **Vault name**, an optional **Optional label** (for the server admin's list), **Master password**, and **Type it again**. Use at least 8 characters.
4. Press **Create shared vault on server**. rContact creates the vault on this device, registers it on the server, turns sync on, locks the vault that was open, and opens the new shared vault. You are its owner.
5. Open **Settings → Shared**. On this vault's card, press **Invite** (or **Members**).
6. Under **Sharing & Members**, optionally type an **Invite label**, then press **Mint member invite**.
7. Copy the one-time code (`rvault-join:v1:…`) with **Copy invite code**. The code is shown once. Send it privately, together with the shared vault's master password, on a separate private channel if you can.
8. Tell the other person the **Sync server address** as well. They need it to join.

**Members** lists **Member tokens** (label, role, created, last used) and **Pending invites**. Secrets are never listed. **Revoke** on a member asks you to confirm; their device loses access and deletes its local copy. **Revoke invite** cancels a code that has not been used.

**Wipe shared vault for all clients** is at the bottom. It asks twice, then deletes the vault on the server. Every client that still syncs it removes its local copy. This cannot be undone.

### Walkthrough: join a shared vault someone sent you

You need the sync server address, the member invite code, and the shared vault's master password from the owner.

**If a vault is already open:**

1. Open **Settings → Shared → Join with Invite**.
2. The form **Join a shared vault** asks for **Sync server address**, **Member invite code**, **Name on this device**, and **Shared vault master password**.
3. Leave **Link it into *[your vault name]* after joining** ticked if you want the shared contacts in your current list. That is the default.
4. Press **Join shared vault**. rContact stores the vault in its private folder as a member vault, shows **Shared vault joined.**, and, if you left the box ticked, links it into the open vault.

**If you are on the unlock screen:**

1. Press **Join a shared vault with an invite…**.
2. Fill in the same fields and press **Join shared vault**. The shared vault is stored privately and opens. Linking happens later from **Settings → Shared** if you want its contacts in another vault's list.

A member can add and edit contacts in the shared vault. A member cannot bulk-export, save a backup of that vault, or move contacts out of it. See [Shared vaults: owner and member](vaults.md#shared-vaults-owner-and-member).

## Settings → Vaults, and switching vaults

Each vault has its own master password and its own sync settings. **Settings → Vaults** lists **Vaults on this device**: the same **Switch**, **Rename**, and **Remove…** actions as **Manage Vaults**. Linking is not on this tab; use **Settings → Shared**.

Picking another vault in the top-bar vault menu, or pressing **Switch**, **locks** the vault that is open. Linked shared vaults lock with it. The unlock screen then asks for the vault you picked. After you unlock that vault, its own linked vaults unlock with it, and sync runs for that vault and those linked vaults.

A vault that is not open does not sync in the background. Open it when you want its changes to catch up.

**Delete Vault from This Device…** removes only this device's copy. If the vault is synced, the copy on the server and on your other devices is not touched.

## When sync happens

Once sync is set up, rContact syncs automatically: shortly after unlocking, a few seconds after you save or delete a contact, and every 5 minutes while the vault is open. Background syncs never pop up errors. On a computer the toolbar shows **Synced just now**, **Synced 2m ago**, **Not synced yet**, **Syncing…**, **Synced with warnings**, or **Offline — will retry**. The **Sync** button still syncs on demand. If sync is not set up, that button is muted and opens **Settings → Sync**.

While a vault is unlocked, changes made on another device usually appear within a second or two. Coming back to the app also syncs straight away.

When sync is set up, rContact also asks the server for this vault's status on unlock and during sync. That refreshes whether this device is the owner or a member, and notices if the token was revoked or the vault was wiped.

Syncing a vault also syncs every unlocked [linked vault](vaults.md#linking-a-shared-vault), each with its own sync settings. A contact someone else adds to a shared vault appears in your combined list after that sync. The link is stored as ordinary encrypted records inside your own vault.

## Conflicts

Offline edits merge field by field, so a phone changed on the PC and a note changed on the iPhone are both kept. If the **same** field changed on both, the newer edit wins and the other version is kept as a contact tagged **conflict copy**. rContact also says how many contacts were changed on two devices and that a copy of each was kept. If the same login changed on both, both passwords are kept as separate logins.

## Changing the master password

Changing the master password on one device does not yet update the other devices' copies. They keep working with the old password until they are joined again. A linked shared vault whose password changed shows **Needs re-unlock** until you use **Re-enter password…**.

## Troubleshooting

### Wrong token

If the token is missing when you save, rContact says **Please enter the sync token.** If the server refuses the token, sync fails with **server rejected the sync token (401)** (or `403`). A mistyped token does **not** delete the vault.

Check **Settings → Sync**: the token must be the one issued for **this** Vault ID. After a token is saved, the field stays empty on purpose; paste the token again if you are not sure it is the current one. Ask the server admin to confirm the token is still active. If they rotated tokens, paste the new one and press **Save Sync Settings**.

A creator token that was never saved produces **Save a creator token in Settings → Shared first.**

### Server unreachable

If the device cannot reach the server, a background sync shows **Offline — will retry**. A tap on **Sync** shows **Sync failed** and the error. rContact tries again by itself.

Check:

- The device is online.
- **Sync server address** matches the URL the server admin gave you, including `https://`.
- If the server uses OpenTunnel, that the tunnel is running and you pasted the tunnel URL, not a local address such as `https://127.0.0.1`.
- The address uses HTTPS, except on localhost, your local network, or Tailscale. A bad address can show **that doesn't look like a valid server URL** or **server URL must use https:// (plain http is only allowed for localhost / LAN testing)**.

### Status messages

| What you see | What it means |
|---|---|
| **Sync off** | This vault has no sync settings yet. |
| **Not synced yet** | Settings are saved; the first sync has not finished. |
| **Syncing…** | A sync is running. |
| **Synced just now** / **Synced 2m ago** | The last sync succeeded. |
| **Synced with warnings** | Sync finished, but some records from the server could not be verified. A banner explains that nothing on this device was deleted. |
| **Offline — will retry** | The last background sync could not reach the server, or the server refused the request. |
| **Sync failed** | A sync you started with the **Sync** button failed. The notice includes the error. |
| **Unlocked** / **Needs re-unlock** / **Missing on this device** | Status of a linked shared vault on **Settings → Shared**. |

If a linked vault is missing, add it on this device (join or sync it), then unlock again. If its password changed, use **Re-enter password** on the notice above the contact list, or **Re-enter password…** on the card.

### Access revoked or vault wiped

If the owner revokes your member token, the unlock screen can show **Access to this shared vault was revoked. The local copy on this device has been deleted.** If the owner wiped the vault: **This shared vault was remotely removed. The local copy on this device has been deleted.** A wrong token or a network problem does not delete a vault. Ask the owner for a new invite if you still need access.
