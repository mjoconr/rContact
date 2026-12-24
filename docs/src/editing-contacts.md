# Editing contacts

![A contact's Overview tab](images/02-contact-detail.png)

## Opening and creating contacts

- Click a contact in the list to open it. On a phone, tap it, and use **‹ Back** to return to the list.
- Press **New** to create a contact. Fill in the details and press **Save**. New contacts are saved in the vault you have open. If a linked vault is unlocked, a **Save into** list lets you save the new contact straight into that shared vault instead.

## The tabs

Each contact has these tabs:

| Tab | What it holds |
|---|---|
| **Overview** | Every filled-in field of the contact on one page. Click a row to jump to the tab where you edit it. |
| **Record** | Name details (prefix, first, middle, last, suffix), title, company, department, categories, and dates such as birthday and anniversary. |
| **Logins** | Website logins: username, password and 2FA codes. See [Logins](logins.md). |
| **Address** | The main address and extra addresses. |
| **Phone** | Phone numbers with labels such as Mobile, Office, Car Phone and Pager. |
| **Email** | Email addresses and web sites. |
| **Notes** | Note 1, Note 2, custom fields and the call log. See [Notes and custom fields](notes.md). |

## Looking up an address

Address lookup helps you type a new address or fix an old one. It works for addresses anywhere in the world.

1. In an address (the **Primary Address** on the Record tab, or any address on the Address tab), press **Look up**.
2. A search bar opens inside the address. It already holds what the address fields contain, so for an old record you can usually press **Search** straight away. For a new contact it starts empty: type part of the address, such as *1 King William St Adelaide*.
3. Press **Enter** or **Search**. Up to five matches appear.
4. Click the right one. rContact fills in **Street**, **City / Suburb**, **State**, **Postcode** and **Country**, then closes the search bar. Fields the match doesn't have, such as the street when you searched for a town, are left as they were. Press **Close** (or **Esc**) to stop without changing anything.

Check the result and press **Save** as usual. For Australian, US and Canadian addresses the state is filled in as the short form (for example **SA**, **NSW**, **CA**). Australian and New Zealand addresses use the suburb for **City / Suburb**.

Results come from [OpenStreetMap](https://www.openstreetmap.org/copyright). Only the text in the search bar is sent, and only when you press **Search**. Nothing is sent while you type. Lookup needs an internet connection. To hide the **Look up** button, turn off **Settings → General → Address lookup**.

## Spell checking

Notes, and text fields such as company, title, department, categories, custom fields, street, suburb and country, are spell-checked and autocorrected on every platform. Names, the state, phone numbers, email addresses, web sites, postcodes, logins, passwords and search are never spell-checked or autocorrected, so they are not changed behind your back. On Linux, install a hunspell dictionary for your language (for example the `hunspell-en-au` package) if words aren't being checked.

## Saving

Changes are saved when you press **Save**. If you try to move to another contact or lock while there are unsaved changes, rContact asks **"Discard changes?"** so you can keep editing or discard them.

## Deleting and Recently Deleted

Press **Delete** to remove a contact. It asks **"Move to Recently Deleted?"** first. Deleted contacts stay in **Recently Deleted** for 30 days, and sync carries the deletion to your other devices. Open **Recently Deleted** to restore a contact or delete it permanently.

## Moving a contact to another vault

Open a contact and press **⇪ Move…** to move it into another vault, for example a shared company vault.

1. Pick the destination vault and type its master password (only needed once per session).
2. Choose **Include Notes** and **Include Logins**. Both are **off by default**, so private notes or passwords are not carried over by accident.
3. Press **Move Contact**.

The contact is written into the other vault first and only then removed from this one. Tick **Keep a copy in this vault** to keep it here as well and link the two copies (the button becomes **Copy Contact**). Contacts with a linked copy show a small **Shared** badge.

If the destination vault is [linked](vaults.md#linking-a-shared-vault), you do not need to type its password again, and the contact stays in this list under that vault's badge. Opening, editing or deleting a shared contact writes to the vault it lives in. Delete moves it to **that** vault's Recently Deleted.
