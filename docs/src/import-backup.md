# Import, backup and export

## Importing a METZ Phones Pro database (desktop)

rContact imports METZ Phones Pro v8.00 `.MDB` files. The import runs on your computer, never changes your original file, and needs no extra software. Close METZ Phones Pro first.

1. On the unlock screen, click **Import a .MDB database…**, or, with a vault open, **Settings → Backup & Import → Import .MDB database…**. On iPhone and iPad the Settings tab is labelled **Backup**, and import is not available.
2. Choose your `.MDB` file, name the new vault and choose a master password.
3. rContact shows a summary of what was imported. Each `.MDB` becomes its own vault.

Import is only available on desktop.

### Command line import

The `rcontact-import` tool is on the [Releases page](https://github.com/mjoconr/rContact/releases/latest).

```bash
# Optional: structure-only check (counts only, no data shown)
rcontact-import --mdb /path/to/contacts.MDB --inspect

# Import into a new vault (asks for a master password twice)
rcontact-import --mdb /path/to/Home.MDB --vault home.vault --name "Home"
```

Other options: `--csv-dir DIR` imports an already exported folder of CSV files, `--append` adds into an existing vault, and `--name` sets the vault name. Copy the resulting `.vault` file into the [vault folder](install.md#where-your-vaults-live). The tool prints only counts, never names, notes or passwords.

## Encrypted backup

**Settings → Backup & Import → 💾 Export Encrypted Backup** saves a copy of the encrypted vault file wherever you choose, such as a USB stick. It opens with the same master password.

You can also copy the vault files from the [vault folder](install.md#where-your-vaults-live).

A **member** of a shared vault cannot save a backup or copy of that vault.

## Emergency Sheet

**Settings → Backup & Import → 🖨 Print Emergency Sheet** prints a page with the vault name, Vault ID, sync server, recovery steps and blank lines to **write the master password by hand**. It never prints the password or any vault contents.

## Export

**Settings → Backup & Import** can export contacts as JSON, CSV or vCard. Login passwords are included, so keep the file private.

A member of a shared vault cannot bulk-export. When you export from a Personal vault, contacts that live in a linked member vault are left out.

## Opening a backup or a vault from elsewhere (desktop)

Pick **📂 Open Existing Vault…** in the vault menu (or **Open an existing vault file…** on the unlock screen) and choose the `.vault` file. It is added to your vault list where it is, without being copied, and opens with its own master password. If the same vault is already in the list, rContact says so instead of adding it twice.
