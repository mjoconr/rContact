//! Whole-vault encrypted storage on top of SQLite.
//!
//! The SQLite file contains **only**:
//! * a header with the vault id and the password-wrapped key bundle
//!   (Argon2id salt/params + XChaCha20-Poly1305-wrapped data key), and
//! * one row per record: random UUID, timestamp, device id, deleted flag and
//!   an XChaCha20-Poly1305 ciphertext of the entire record (every field:
//!   names, phones, custom fields, categories, notes, call log, logins…).
//!
//! Nothing human-readable is ever written to disk. Decrypted contacts live in
//! RAM only while the vault is unlocked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::{self, KdfParams, KeyBundle, SecretKey};
use crate::lock::LockSettings;
use crate::merge::{self, Version};
use crate::model::*;
use crate::scanner::{self, CredentialSuggestion, NoteScan};
use crate::search::{ContactSummary, SearchIndex};
use crate::sync::{sanitize_sync_token, valid_vault_id, validate_server_url, Envelope, SyncInvite};
use crate::{now_ms, Error, Result};

const FORMAT: i64 = 1;

/// Per-vault sync settings (stored encrypted in the local vault file only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    pub server_url: String,
    pub token: String,
}

/// Role of this device's sync token on a shared vault.
/// Existing / local vaults default to [`SyncRole::Owner`] so older files keep
/// working unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncRole {
    #[default]
    Owner,
    Member,
}

impl SyncRole {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncRole::Owner => "owner",
            SyncRole::Member => "member",
        }
    }

    pub fn parse(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("member") {
            SyncRole::Member
        } else {
            SyncRole::Owner
        }
    }

    pub fn is_member(self) -> bool {
        matches!(self, SyncRole::Member)
    }
}

/// Default number of days a contact stays restorable in *Recently Deleted*.
pub const TRASH_RETENTION_DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Result of [`Vault::transfer_contact_to`] (share / move between vaults).
#[derive(Debug, Clone)]
pub struct TransferOutcome {
    /// The source contact after recording the share link; `None` after a move.
    pub source: Option<Contact>,
    /// The record as stored in the target vault.
    pub target: Contact,
    pub target_vault_name: String,
    /// `true` when the source contact was deleted (tombstoned) by a move.
    pub source_removed: bool,
}

/// Summary of one sync merge step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyReport {
    pub applied: usize,
    pub merged: usize,
    pub conflicts: usize,
    pub conflict_copies: usize,
    pub rejected: usize,
    /// Index (into the applied slice) of the first envelope that was
    /// rejected, if any. Sync uses it to keep its stored position *before*
    /// that envelope, so it is pulled again instead of silently skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_rejected: Option<usize>,
}

/// A stored record this device could not load (see [`Vault::quarantined_records`]).
///
/// The record stays untouched in the vault file: it is never shown, edited,
/// deleted or (when damaged) pushed from this device, and everything else in
/// the vault keeps working.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantinedRecord {
    pub id: String,
    /// The record's `kind` when it could be decrypted (e.g. a record type
    /// added by a newer version of rContact).
    pub kind_hint: Option<String>,
    /// Human-readable explanation (never contains decrypted data).
    pub reason: String,
    /// `true` when the stored ciphertext failed to decrypt (local damage).
    /// Such rows are kept out of sync pushes so they can't overwrite the good
    /// copy on the server.
    pub unreadable: bool,
}

struct RecordRow {
    updated_at: i64,
    device_id: String,
    deleted: bool,
    ciphertext: Vec<u8>,
    base: Option<Vec<u8>>,
    dirty: bool,
}

pub struct Vault {
    conn: Connection,
    path: PathBuf,
    vault_id: String,
    key: SecretKey,
    bundle: KeyBundle,
    device_id: String,
    meta: VaultMeta,
    contacts: HashMap<String, Contact>,
    index: SearchIndex,
    quarantined: Vec<QuarantinedRecord>,
    /// Linked shared vaults (encrypted records of kind `vault_link`).
    links: HashMap<String, VaultLink>,
}

impl Drop for Vault {
    /// Locking = dropping the vault: wipe every decrypted contact (names,
    /// notes, logins…) from memory. The data key itself is a [`SecretKey`]
    /// and zeroizes on its own; the search index wipes itself too.
    fn drop(&mut self) {
        self.wipe_contacts();
        self.wipe_links();
        self.meta.name.zeroize();
        self.meta.description.zeroize();
    }
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("path", &self.path)
            .field("vault_id", &self.vault_id)
            .finish()
    }
}

/// Create `path` as a new, empty file readable only by the current user
/// (`0600` on Unix). Fails if the file already exists, so a vault or backup is
/// never silently overwritten (and there is no exists-then-create race).
fn create_private_file(path: &Path) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(Error::AlreadyExists(path.display().to_string()))
        }
        Err(e) => Err(e.into()),
    }
}

/// Tighten an existing vault file to `0600` on Unix (no-op elsewhere; on
/// Windows the per-user app-data folder ACL already restricts access).
fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path)?;
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn open_conn(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=DELETE;
         PRAGMA secure_delete=ON;
         PRAGMA foreign_keys=ON;
         CREATE TABLE IF NOT EXISTS header (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             format INTEGER NOT NULL,
             vault_id TEXT NOT NULL,
             keybundle TEXT NOT NULL,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS records (
             record_id TEXT PRIMARY KEY,
             updated_at INTEGER NOT NULL,
             device_id TEXT NOT NULL,
             deleted INTEGER NOT NULL DEFAULT 0,
             ciphertext BLOB NOT NULL,
             base BLOB,
             dirty INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE IF NOT EXISTS local_state (
             key TEXT PRIMARY KEY,
             value BLOB NOT NULL
         );",
    )?;
    Ok(conn)
}

impl Vault {
    /// Create a new vault with production Argon2id parameters.
    pub fn create(path: impl AsRef<Path>, name: &str, password: &str) -> Result<Self> {
        Self::create_with_kdf(path, name, password, KdfParams::recommended())
    }

    pub fn create_with_kdf(
        path: impl AsRef<Path>,
        name: &str,
        password: &str,
        kdf: KdfParams,
    ) -> Result<Self> {
        if password.chars().count() < 4 {
            return Err(Error::Invalid(
                "master password must be at least 4 characters".into(),
            ));
        }
        let vault_id = uuid::Uuid::new_v4().to_string();
        let dek = SecretKey::generate();
        let bundle = KeyBundle::create(&vault_id, password, kdf, &dek)?;
        let mut v = Self::init_file(path.as_ref(), bundle, dek)?;
        v.set_meta(VaultMeta {
            name: name.to_string(),
            custom_labels: default_custom_labels(),
            ..Default::default()
        })?;
        Ok(v)
    }

    /// Create a local vault file from a key bundle fetched from the sync server
    /// (joining an existing vault on a new device).
    pub fn create_from_bundle(
        path: impl AsRef<Path>,
        bundle: KeyBundle,
        password: &str,
    ) -> Result<Self> {
        let dek = bundle.unlock(password)?;
        let v = Self::init_file(path.as_ref(), bundle, dek)?;
        v.set_local("keyring_pushed", b"1")?;
        Ok(v)
    }

    fn init_file(path: &Path, bundle: KeyBundle, dek: SecretKey) -> Result<Self> {
        create_private_file(path)?;
        let conn = open_conn(path)?;
        conn.execute(
            "INSERT INTO header (id, format, vault_id, keybundle, created_at) VALUES (1, ?1, ?2, ?3, ?4)",
            params![FORMAT, bundle.vault_id, serde_json::to_string(&bundle)?, now_ms()],
        )?;
        let device_id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO local_state (key, value) VALUES ('device_id', ?1)",
            params![device_id.as_bytes()],
        )?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            vault_id: bundle.vault_id.clone(),
            key: dek,
            bundle,
            device_id,
            meta: VaultMeta::default(),
            contacts: HashMap::new(),
            index: SearchIndex::new(),
            quarantined: Vec::new(),
            links: HashMap::new(),
        })
    }

    /// Unlock an existing vault. Wrong password → [`Error::WrongPassword`].
    pub fn open(path: impl AsRef<Path>, password: &str) -> Result<Self> {
        // The password unwraps the key bundle, which authenticates the key.
        Self::open_inner(path.as_ref(), |bundle| bundle.unlock(password), false)
    }

    fn open_inner(
        path: &Path,
        unlock: impl FnOnce(&KeyBundle) -> Result<SecretKey>,
        verify_key: bool,
    ) -> Result<Self> {
        if !path.exists() {
            return Err(Error::NotFound(path.display().to_string()));
        }
        restrict_permissions(path)?;
        let conn = open_conn(path)?;
        let (vault_id, bundle_json): (String, String) = conn
            .query_row(
                "SELECT vault_id, keybundle FROM header WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| Error::Invalid("not an rContact vault".into()))?;
        let bundle: KeyBundle = serde_json::from_str(&bundle_json)?;
        if bundle.vault_id != vault_id {
            return Err(Error::Invalid("vault header mismatch".into()));
        }
        let key = unlock(&bundle)?;
        let device_id: String = conn
            .query_row(
                "SELECT value FROM local_state WHERE key = 'device_id'",
                [],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut v = Self {
            conn,
            path: path.to_path_buf(),
            vault_id,
            key,
            bundle,
            device_id,
            meta: VaultMeta::default(),
            contacts: HashMap::new(),
            index: SearchIndex::new(),
            quarantined: Vec::new(),
            links: HashMap::new(),
        };
        // A raw data key is not checked by the key bundle. Since one unreadable
        // record no longer stops the vault from opening, prove the key opens at
        // least one stored record before writing or loading anything.
        if verify_key && v.key_opens_a_record()? == Some(false) {
            return Err(Error::Decrypt);
        }
        v.upgrade_legacy_tombstones()?;
        v.reload()?;
        Ok(v)
    }

    /// `Some(true)` if the data key authenticates at least one stored record
    /// (live record or sealed tombstone), `Some(false)` if there are records
    /// but none of them, `None` for a vault with no records yet.
    fn key_opens_a_record(&self) -> Result<Option<bool>> {
        let rows: Vec<(String, bool, Vec<u8>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT record_id, deleted, ciphertext FROM records WHERE length(ciphertext) > 0",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get(2)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let mut any = false;
        for (id, deleted, ct) in rows {
            if id == KEYRING_RECORD_ID {
                continue;
            }
            any = true;
            let ok = if deleted {
                crypto::verify_tombstone(&self.key, &self.vault_id, &id, &ct)
            } else {
                crypto::decrypt(&self.key, &ct, &crypto::record_aad(&self.vault_id, &id)).is_ok()
            };
            if ok {
                return Ok(Some(true));
            }
        }
        Ok(any.then_some(false))
    }

    /// Vaults written before tombstones were authenticated stored deletions
    /// with an empty ciphertext. Seal those and queue them for re-push so they
    /// sync as verifiable deletes.
    fn upgrade_legacy_tombstones(&mut self) -> Result<()> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT record_id FROM records WHERE deleted = 1 AND length(ciphertext) = 0",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for id in ids {
            let t = crypto::seal_tombstone(&self.key, &self.vault_id, &id)?;
            self.conn.execute(
                // dirty = 1: re-push so other devices get a verifiable delete.
                "UPDATE records SET ciphertext = ?1, dirty = 1 WHERE record_id = ?2",
                params![t, id],
            )?;
        }
        Ok(())
    }

    /// Re-read and decrypt every record into memory.
    ///
    /// A record that can't be decrypted or parsed (damaged on disk, or a
    /// record type from a newer rContact) does not stop the vault from
    /// opening: it is listed in [`Self::quarantined_records`] and left alone.
    fn reload(&mut self) -> Result<()> {
        self.wipe_contacts();
        self.wipe_links();
        self.index = SearchIndex::new();
        self.quarantined.clear();
        let rows: Vec<(String, Vec<u8>)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT record_id, ciphertext FROM records WHERE deleted = 0")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for (id, ct) in rows {
            if id == KEYRING_RECORD_ID {
                continue;
            }
            let payload = match self.load_record(&id, &ct) {
                Ok(p) => p,
                Err(q) => {
                    self.quarantined.push(q);
                    continue;
                }
            };
            match payload {
                RecordPayload::Contact(c) => {
                    // Trashed contacts stay in `contacts` (so they can be
                    // restored) but never enter the search index.
                    if c.deleted_at.is_none() {
                        self.index.upsert(&c);
                    }
                    self.contacts.insert(id, c);
                }
                RecordPayload::Meta(m) => self.meta = m,
                RecordPayload::VaultLink(link) => {
                    if !link.target_vault_id.is_empty() {
                        self.links.insert(link.target_vault_id.clone(), link);
                    }
                }
                RecordPayload::Unknown { kind, .. } => {
                    let shown: String = kind.chars().filter(|c| !c.is_control()).take(40).collect();
                    self.quarantined.push(QuarantinedRecord {
                        id,
                        reason: format!(
                            "record type \"{shown}\" is not supported by this version of rContact (it was probably created by a newer version — update rContact on this device)"
                        ),
                        kind_hint: Some(shown),
                        unreadable: false,
                    });
                }
            }
        }
        Ok(())
    }

    /// Decrypt and parse one stored record for [`Self::reload`].
    fn load_record(
        &self,
        id: &str,
        ct: &[u8],
    ) -> std::result::Result<RecordPayload, QuarantinedRecord> {
        let Ok(plain) = crypto::decrypt(&self.key, ct, &crypto::record_aad(&self.vault_id, id))
        else {
            return Err(QuarantinedRecord {
                id: id.to_string(),
                kind_hint: None,
                reason: "the stored record could not be decrypted (the vault file is damaged at this record)".into(),
                unreadable: true,
            });
        };
        serde_json::from_slice::<RecordPayload>(&plain).map_err(|_| {
            // Never put the serde error text in the reason: it can quote
            // decrypted field values.
            let kind_hint = serde_json::from_slice::<Value>(&plain)
                .ok()
                .and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_string))
                .map(|k| k.chars().filter(|c| !c.is_control()).take(40).collect());
            QuarantinedRecord {
                id: id.to_string(),
                kind_hint,
                reason:
                    "the record's contents are not in a format this version of rContact can read"
                        .into(),
                unreadable: false,
            }
        })
    }

    /// Records that are stored in the vault but could not be loaded on this
    /// device (damaged, or a record type from a newer rContact). They are kept
    /// as they are; see [`QuarantinedRecord`].
    pub fn quarantined_records(&self) -> &[QuarantinedRecord] {
        &self.quarantined
    }

    fn is_quarantined(&self, id: &str) -> bool {
        self.quarantined.iter().any(|q| q.id == id)
    }

    fn refuse_quarantined(&self, id: &str) -> Result<()> {
        if self.is_quarantined(id) {
            return Err(Error::Invalid(
                "this record can't be read on this device, so it can't be changed here (it has been left untouched)".into(),
            ));
        }
        Ok(())
    }

    fn wipe_contacts(&mut self) {
        for c in self.contacts.values_mut() {
            c.zeroize();
        }
        self.contacts.clear();
    }

    fn wipe_links(&mut self) {
        for l in self.links.values_mut() {
            l.zeroize();
        }
        self.links.clear();
    }

    // ------------------------------------------------------------------ accessors

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn vault_id(&self) -> &str {
        &self.vault_id
    }
    pub fn device_id(&self) -> &str {
        &self.device_id
    }
    pub fn meta(&self) -> &VaultMeta {
        &self.meta
    }
    pub fn key_bundle(&self) -> &KeyBundle {
        &self.bundle
    }
    /// Number of active contacts (Recently Deleted ones are not counted).
    pub fn contact_count(&self) -> usize {
        self.contacts
            .values()
            .filter(|c| c.deleted_at.is_none())
            .count()
    }
    /// Look a contact up by id. Also finds contacts in Recently Deleted.
    pub fn get_contact(&self, id: &str) -> Option<&Contact> {
        self.contacts.get(id)
    }
    /// Active contacts (Recently Deleted ones are skipped).
    pub fn contacts(&self) -> impl Iterator<Item = &Contact> {
        self.contacts.values().filter(|c| c.deleted_at.is_none())
    }

    /// A–Z + text search. `letter`: `None`/`"All"`, `"A"`..`"Z"`, or `"#"`.
    pub fn search(&self, query: &str, letter: Option<&str>) -> Vec<ContactSummary> {
        self.index.search(query, letter)
    }

    pub fn list(&self) -> Vec<ContactSummary> {
        self.index.search("", None)
    }

    // ------------------------------------------------------------------ crypto helpers

    fn encrypt_payload(&self, record_id: &str, payload: &RecordPayload) -> Result<Vec<u8>> {
        let plain = Zeroizing::new(serde_json::to_vec(payload)?);
        crypto::encrypt(
            &self.key,
            &plain,
            &crypto::record_aad(&self.vault_id, record_id),
        )
    }

    fn decrypt_value(&self, record_id: &str, ct: &[u8]) -> Result<Value> {
        let plain = crypto::decrypt(
            &self.key,
            ct,
            &crypto::record_aad(&self.vault_id, record_id),
        )?;
        Ok(serde_json::from_slice(&plain)?)
    }

    fn row(&self, record_id: &str) -> Result<Option<RecordRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT updated_at, device_id, deleted, ciphertext, base, dirty FROM records WHERE record_id = ?1",
                params![record_id],
                |r| {
                    Ok(RecordRow {
                        updated_at: r.get(0)?,
                        device_id: r.get(1)?,
                        deleted: r.get::<_, i64>(2)? != 0,
                        ciphertext: r.get(3)?,
                        base: r.get(4)?,
                        dirty: r.get::<_, i64>(5)? != 0,
                    })
                },
            )
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    fn write_row(
        &self,
        record_id: &str,
        updated_at: i64,
        device_id: &str,
        deleted: bool,
        ciphertext: &[u8],
        base: Option<&[u8]>,
        dirty: bool,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO records (record_id, updated_at, device_id, deleted, ciphertext, base, dirty)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(record_id) DO UPDATE SET updated_at = ?2, device_id = ?3, deleted = ?4,
                 ciphertext = ?5, base = ?6, dirty = ?7",
            params![record_id, updated_at, device_id, i64::from(deleted), ciphertext, base, i64::from(dirty)],
        )?;
        Ok(())
    }

    fn next_timestamp(&self, record_id: &str) -> Result<i64> {
        let prev = self.row(record_id)?.map(|r| r.updated_at).unwrap_or(0);
        Ok(now_ms().max(prev + 1))
    }

    /// Local edit: encrypt & store, mark dirty (keeps the existing sync base).
    fn store_local(&mut self, record_id: &str, payload: &RecordPayload, ts: i64) -> Result<()> {
        // Never overwrite a record this device couldn't read.
        self.refuse_quarantined(record_id)?;
        let ct = self.encrypt_payload(record_id, payload)?;
        let base = self.row(record_id)?.and_then(|r| r.base);
        self.write_row(
            record_id,
            ts,
            &self.device_id.clone(),
            false,
            &ct,
            base.as_deref(),
            true,
        )
    }

    // ------------------------------------------------------------------ meta

    pub fn set_meta(&mut self, mut meta: VaultMeta) -> Result<()> {
        let ts = self.next_timestamp(META_RECORD_ID)?;
        meta.updated_at = ts;
        meta.device_id = self.device_id.clone();
        self.store_local(META_RECORD_ID, &RecordPayload::Meta(meta.clone()), ts)?;
        self.meta = meta;
        Ok(())
    }

    /// Rename the vault. The name lives in the vault's (encrypted) metadata,
    /// so it syncs to the other devices like any other change.
    pub fn set_vault_name(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("vault name must not be empty".into()));
        }
        let mut m = self.meta.clone();
        m.name = name.to_string();
        self.set_meta(m)
    }

    // ------------------------------------------------------------------ contacts CRUD

    /// Create or update a contact. Returns the stored version.
    pub fn upsert_contact(&mut self, mut c: Contact) -> Result<Contact> {
        if c.id.is_empty() {
            c.id = uuid::Uuid::new_v4().to_string();
        }
        if c.id.starts_with("__") {
            return Err(Error::Invalid("reserved id".into()));
        }
        // vault_id is runtime routing only; never persist it in the record.
        c.vault_id.clear();
        // Login passwords the UI never revealed arrive masked: put the stored
        // values back so an edit can never overwrite them.
        let id = c.id.clone();
        crate::redact::restore_masked(&mut c, self.contacts.get(&id))?;
        let ts = self.next_timestamp(&c.id)?;
        c.updated_at = ts;
        c.device_id = self.device_id.clone();
        let previous = self.contacts.get(&c.id);
        for cr in &mut c.credentials {
            if cr.id.is_empty() {
                cr.id = uuid::Uuid::new_v4().to_string();
            }
            if cr.created_at == 0 {
                cr.created_at = ts;
            }
            // Password history: never lose what was stored before.
            if let Some(old) = previous.and_then(|p| p.credentials.iter().find(|o| o.id == cr.id)) {
                if cr.password_history.is_empty() && !old.password_history.is_empty() {
                    cr.password_history = old.password_history.clone();
                }
                if old.password != cr.password {
                    let old_pw = old.password.clone();
                    cr.push_history(&old_pw, ts);
                    cr.updated_at = ts;
                }
            }
        }
        self.store_local(&c.id, &RecordPayload::Contact(c.clone()), ts)?;
        if c.deleted_at.is_none() {
            self.index.upsert(&c);
        } else {
            self.index.remove(&c.id);
        }
        self.contacts.insert(c.id.clone(), c.clone());
        Ok(c)
    }

    /// Bulk insert in one transaction (used by the importer).
    pub fn upsert_many(&mut self, contacts: Vec<Contact>) -> Result<usize> {
        self.conn.execute_batch("BEGIN")?;
        let mut n = 0;
        for c in contacts {
            if let Err(e) = self.upsert_contact(c) {
                let _ = self.conn.execute_batch("ROLLBACK");
                self.reload()?;
                return Err(e);
            }
            n += 1;
        }
        self.conn.execute_batch("COMMIT")?;
        Ok(n)
    }

    // ------------------------------------------------------------------ Recently Deleted

    /// Move a contact to *Recently Deleted*. Nothing is lost: the full record
    /// stays (encrypted) and syncs as a normal edit carrying `deleted_at`, so
    /// every device hides it too. Trashing an already trashed contact keeps
    /// its original deletion time.
    pub fn trash_contact(&mut self, id: &str) -> Result<()> {
        let mut c = self
            .contacts
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))?;
        if c.deleted_at.is_some() {
            return Ok(());
        }
        c.deleted_at = Some(now_ms());
        self.upsert_contact(c)?;
        Ok(())
    }

    /// Bring a contact back from *Recently Deleted* (no-op if it is active).
    pub fn restore_contact(&mut self, id: &str) -> Result<Contact> {
        let mut c = self
            .contacts
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))?;
        if c.deleted_at.is_none() {
            return Ok(c);
        }
        c.deleted_at = None;
        self.upsert_contact(c)
    }

    /// Contacts in *Recently Deleted*, most recently deleted first.
    pub fn list_trashed(&self) -> Result<Vec<ContactSummary>> {
        let mut out: Vec<ContactSummary> = self
            .contacts
            .values()
            .filter(|c| c.deleted_at.is_some())
            .map(crate::search::summarize)
            .collect();
        out.sort_by(|a, b| {
            b.deleted_at
                .cmp(&a.deleted_at)
                .then_with(|| {
                    a.display_name
                        .to_lowercase()
                        .cmp(&b.display_name.to_lowercase())
                })
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Number of contacts in *Recently Deleted*.
    pub fn trash_count(&self) -> usize {
        self.contacts
            .values()
            .filter(|c| c.deleted_at.is_some())
            .count()
    }

    /// Permanently delete a contact that is in *Recently Deleted* (writes the
    /// sealed sync tombstone). Refuses active contacts, so a stray call can
    /// never skip the trash.
    pub fn purge_contact(&mut self, id: &str) -> Result<()> {
        match self.contacts.get(id) {
            None => Err(Error::NotFound(id.into())),
            Some(c) if c.deleted_at.is_none() => Err(Error::Invalid(
                "only contacts in Recently Deleted can be deleted permanently".into(),
            )),
            Some(_) => self.delete_contact(id),
        }
    }

    /// Permanently delete everything in *Recently Deleted*; returns how many.
    pub fn empty_trash(&mut self) -> Result<usize> {
        let ids: Vec<String> = self
            .contacts
            .values()
            .filter(|c| c.deleted_at.is_some())
            .map(|c| c.id.clone())
            .collect();
        for id in &ids {
            self.delete_contact(id)?;
        }
        Ok(ids.len())
    }

    /// Permanently delete contacts that have been in *Recently Deleted* for
    /// more than `retention_days` days; returns how many were purged.
    pub fn purge_expired_trash(&mut self, retention_days: i64) -> Result<usize> {
        let cutoff = now_ms().saturating_sub(retention_days.saturating_mul(DAY_MS));
        let ids: Vec<String> = self
            .contacts
            .values()
            .filter(|c| c.deleted_at.is_some_and(|t| t < cutoff))
            .map(|c| c.id.clone())
            .collect();
        for id in &ids {
            self.delete_contact(id)?;
        }
        Ok(ids.len())
    }

    /// Permanently delete (tombstone) a contact, skipping Recently Deleted.
    /// Used by "move to another vault"; the UI's Delete button uses
    /// [`Self::trash_contact`] instead.
    pub fn delete_contact(&mut self, id: &str) -> Result<()> {
        self.refuse_quarantined(id)?;
        let row = self.row(id)?.ok_or_else(|| Error::NotFound(id.into()))?;
        let ts = now_ms().max(row.updated_at + 1);
        let tombstone = crypto::seal_tombstone(&self.key, &self.vault_id, id)?;
        self.write_row(
            id,
            ts,
            &self.device_id.clone(),
            true,
            &tombstone,
            row.base.as_deref(),
            true,
        )?;
        self.contacts.remove(id);
        self.index.remove(id);
        Ok(())
    }

    // ------------------------------------------------------------------ sharing

    /// Share contact `id` from this vault into `target` ("Share to Company"):
    /// keeps the contact here and maintains a linked copy there.
    ///
    /// Same as [`Self::transfer_contact_to`] with `keep_copy = true`.
    pub fn share_contact_to(
        &mut self,
        id: &str,
        target: &mut Vault,
        include_notes: bool,
        include_logins: bool,
    ) -> Result<(Contact, Contact)> {
        let out = self.transfer_contact_to(id, target, include_notes, include_logins, true)?;
        let source = out
            .source
            .ok_or_else(|| Error::Invalid("internal: source missing".into()))?;
        Ok((source, out.target))
    }

    /// **Move** contact `id` into `target`: writes it into the target vault
    /// first and, only after that succeeded, removes it from this vault with a
    /// tombstone so sync tells other devices about the removal.
    ///
    /// Same as [`Self::transfer_contact_to`] with `keep_copy = false`.
    pub fn move_contact_to(
        &mut self,
        id: &str,
        target: &mut Vault,
        include_notes: bool,
        include_logins: bool,
    ) -> Result<(Contact, bool)> {
        let out = self.transfer_contact_to(id, target, include_notes, include_logins, false)?;
        Ok((out.target, out.source_removed))
    }

    /// Copy or move a contact into another vault.
    ///
    /// * The contact is written into the **target** vault first, encrypted under
    ///   the **target** vault's key — no key material ever crosses vaults.
    /// * `include_notes` / `include_logins` default to `false` in the UI. When
    ///   off, Notes (note1/note2, call-log notes) and Logins are **not copied**.
    ///   If the target already has a linked copy, whatever that copy holds in
    ///   those fields is left untouched.
    /// * If the source contact was already shared into this target, the same
    ///   target record is updated instead of creating a second one.
    /// * `keep_copy = true`: the source contact stays and records/updates a
    ///   [`SharedRecordLink`] (linked-copy behaviour).
    /// * `keep_copy = false` (**move**): after the target write succeeded the
    ///   source contact is deleted, leaving a tombstone marked dirty for sync.
    ///   If that delete fails, the target record is still there and the result
    ///   reports `source_removed = false`.
    pub fn transfer_contact_to(
        &mut self,
        id: &str,
        target: &mut Vault,
        include_notes: bool,
        include_logins: bool,
        keep_copy: bool,
    ) -> Result<TransferOutcome> {
        if target.vault_id == self.vault_id {
            return Err(Error::Invalid(
                "choose a different vault to move into".into(),
            ));
        }
        // Members may add and edit contacts inside the shared vault, and other
        // vaults may move contacts *into* it. Moving or copying a contact *out*
        // of a member vault is refused.
        if self.sync_role()?.is_member() {
            return Err(Error::MemberRestricted(
                "Contacts in a shared member vault cannot be moved or copied out to another vault."
                    .into(),
            ));
        }
        let mut source = self
            .contacts
            .get(id)
            .filter(|c| c.deleted_at.is_none())
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))?;
        let existing_link = source
            .shared_links
            .iter()
            .position(|l| l.target_vault_id == target.vault_id);
        let existing_copy = existing_link
            .map(|i| source.shared_links[i].target_record_id.clone())
            .and_then(|rid| target.get_contact(&rid).cloned());

        let mut copy = source.clone();
        // The copy in the other vault doesn't carry this vault's share links.
        copy.shared_links.clear();
        copy.conflict_of = None;
        copy.deleted_at = None;
        match &existing_copy {
            Some(prev) => {
                copy.id = prev.id.clone();
                if !include_notes {
                    copy.note1 = prev.note1.clone();
                    copy.note2 = prev.note2.clone();
                    copy.call_log = prev.call_log.clone();
                }
                if !include_logins {
                    copy.credentials = prev.credentials.clone();
                }
            }
            None => {
                copy.id = uuid::Uuid::new_v4().to_string();
                if !include_notes {
                    copy.note1.clear();
                    copy.note2.clear();
                    copy.call_log.clear();
                }
                if !include_logins {
                    copy.credentials.clear();
                }
            }
        }
        if include_logins {
            // Fresh login ids in the target so the two vaults never collide.
            for cr in &mut copy.credentials {
                let ns = uuid::Uuid::NAMESPACE_OID;
                cr.id = uuid::Uuid::new_v5(&ns, format!("{}|{}", copy.id, cr.id).as_bytes())
                    .to_string();
            }
        }
        // 1. Write & persist into the target vault FIRST.
        let copy = target.upsert_contact(copy)?;
        let target_vault_name = target.meta.name.clone();

        if !keep_copy {
            // 2. Only now remove the source, as a sync tombstone.
            let source_removed = self.delete_contact(id).is_ok();
            return Ok(TransferOutcome {
                source: None,
                target: copy,
                target_vault_name,
                source_removed,
            });
        }

        let link = SharedRecordLink {
            target_vault_id: target.vault_id.clone(),
            target_vault_name: target_vault_name.clone(),
            target_record_id: copy.id.clone(),
            shared_at: now_ms(),
            include_notes,
            include_logins,
        };
        match existing_link {
            Some(i) => source.shared_links[i] = link,
            None => source.shared_links.push(link),
        }
        let source = self.upsert_contact(source)?;
        Ok(TransferOutcome {
            source: Some(source),
            target: copy,
            target_vault_name,
            source_removed: false,
        })
    }

    // ------------------------------------------------------------------ backup & quick unlock

    /// Write a consistent, still fully encrypted copy of this vault file to
    /// `dest` (SQLite `VACUUM INTO`, so the copy is a clean snapshot even while
    /// the vault is open). Refuses to overwrite an existing file.
    pub fn backup_to(&self, dest: impl AsRef<Path>) -> Result<()> {
        self.require_owner_extract("backup or save a copy of")?;
        let dest = dest.as_ref();
        if dest.exists() {
            return Err(Error::AlreadyExists(dest.display().to_string()));
        }
        let tmp = dest.with_extension("rcontact-backup-tmp");
        let _ = std::fs::remove_file(&tmp);
        // SQLite accepts an existing *empty* file for VACUUM INTO; creating it
        // ourselves makes the backup owner-only (0600) from the first byte.
        create_private_file(&tmp)?;
        let tmp_str = tmp
            .to_str()
            .ok_or_else(|| Error::Invalid("backup path is not valid UTF-8".into()))?;
        self.conn.execute("VACUUM INTO ?1", params![tmp_str])?;
        // Verify before publishing: header present and record count matches.
        let check = Connection::open(&tmp)?;
        let ok: (String, i64) = check.query_row(
            "SELECT (SELECT vault_id FROM header WHERE id = 1), (SELECT COUNT(*) FROM records)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        drop(check);
        if ok.0 != self.vault_id || ok.1 != self.raw_record_count()? {
            let _ = std::fs::remove_file(&tmp);
            return Err(Error::Invalid("backup verification failed".into()));
        }
        restrict_permissions(&tmp)?;
        std::fs::rename(&tmp, dest)?;
        Ok(())
    }

    /// Read a vault file's id without unlocking it (the id is not secret).
    pub fn peek_vault_id(path: impl AsRef<Path>) -> Result<String> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(Error::NotFound(path.display().to_string()));
        }
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.query_row("SELECT vault_id FROM header WHERE id = 1", [], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::Invalid("not an rContact vault".into()))
    }

    /// The raw data key, for storing in the OS keychain ("Quick Unlock").
    /// Handle with care: whoever has it can read this vault.
    pub fn export_data_key(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.key.as_bytes().to_vec())
    }

    /// Unlock with a data key previously obtained from [`Self::export_data_key`].
    /// A wrong key fails AEAD authentication and is reported as a wrong password.
    pub fn open_with_key(path: impl AsRef<Path>, key: &[u8]) -> Result<Self> {
        let path = path.as_ref();
        let key = SecretKey::from_bytes(key)?;
        Self::open_inner(path, |_| Ok(key), true).map_err(|e| match e {
            Error::Decrypt => Error::WrongPassword,
            other => other,
        })
    }

    // ------------------------------------------------------------------ note scanner helpers

    pub fn scan_notes(&self, id: &str) -> Result<NoteScan> {
        let c = self
            .contacts
            .get(id)
            .ok_or_else(|| Error::NotFound(id.into()))?;
        Ok(scanner::scan_contact(c))
    }

    /// One-click "move into a Login": adds the credential and replaces **only**
    /// the password / PIN value in the source note with
    /// `[moved to Login: <label>]` (URL, username, labels and the rest of the
    /// note stay as they are). Both changes are saved together.
    ///
    /// The note must still hold exactly `suggestion.password` at
    /// `value_start..value_end`; if it was edited since it was scanned, nothing
    /// is changed and an error asks for a fresh scan.
    pub fn extract_credential(
        &mut self,
        id: &str,
        suggestion: &CredentialSuggestion,
    ) -> Result<Contact> {
        self.extract_credentials(id, std::slice::from_ref(suggestion))
    }

    /// Move several suggestions of one contact into Logins in a single save.
    /// Values are replaced back-to-front per note so earlier offsets stay valid.
    pub fn extract_credentials(
        &mut self,
        id: &str,
        suggestions: &[CredentialSuggestion],
    ) -> Result<Contact> {
        let mut c = self
            .contacts
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))?;
        let stale = || {
            Error::Invalid(
                "the note changed since it was scanned, so nothing was moved; \
                 please reopen the contact and try again"
                    .into(),
            )
        };
        let mut note1_edits: Vec<(usize, usize, String)> = Vec::new();
        let mut note2_edits: Vec<(usize, usize, String)> = Vec::new();
        for s in suggestions {
            if s.password.is_empty() {
                // Username-only suggestion: nothing secret to take out of the note.
                continue;
            }
            let (note, edits) = match s.source_field.as_str() {
                "note1" => (&c.note1, &mut note1_edits),
                "note2" => (&c.note2, &mut note2_edits),
                other => return Err(Error::Invalid(format!("unknown note field {other:?}"))),
            };
            let (start, end) = match (s.value_start, s.value_end) {
                (Some(a), Some(b)) => (a, b),
                // Older clients send no span: locate the value with a fresh scan.
                _ => scanner::scan_note(note, &s.source_field, "")
                    .into_iter()
                    .find(|x| x.password == s.password)
                    .and_then(|x| x.value_start.zip(x.value_end))
                    .ok_or_else(stale)?,
            };
            if note.get(start..end) != Some(s.password.as_str()) {
                return Err(stale());
            }
            edits.push((start, end, scanner::moved_marker(&s.label)));
        }
        if !note1_edits.is_empty() {
            c.note1 = scanner::replace_spans(&c.note1, &note1_edits).ok_or_else(stale)?;
        }
        if !note2_edits.is_empty() {
            c.note2 = scanner::replace_spans(&c.note2, &note2_edits).ok_or_else(stale)?;
        }
        for s in suggestions {
            c.credentials.push(s.to_credential());
        }
        self.upsert_contact(c)
    }

    /// Clean-up for Logins moved by earlier versions, which left the password
    /// in the note: replace every scanner-detected password / PIN in
    /// `note1` / `note2` whose exact value is already saved as one of this
    /// contact's Logins with `[moved to Login: <label>]`, in one save.
    /// Returns the updated contact and how many values were replaced
    /// (0 = nothing to do, nothing saved).
    pub fn clean_moved_secrets(&mut self, id: &str) -> Result<(Contact, usize)> {
        let mut c = self
            .contacts
            .get(id)
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))?;
        let found = scanner::moved_secrets(&c);
        if found.is_empty() {
            return Ok((c, 0));
        }
        let edits = |field: &str| -> Vec<(usize, usize, String)> {
            found
                .iter()
                .filter(|m| m.source_field == field)
                .map(|m| (m.value_start, m.value_end, scanner::moved_marker(&m.label)))
                .collect()
        };
        let bad = || Error::Invalid("could not update the note".into());
        c.note1 = scanner::replace_spans(&c.note1, &edits("note1")).ok_or_else(bad)?;
        c.note2 = scanner::replace_spans(&c.note2, &edits("note2")).ok_or_else(bad)?;
        let saved = self.upsert_contact(c)?;
        Ok((saved, found.len()))
    }

    /// Check that `password` is this vault's master password, without changing
    /// anything. Derives the key-encryption key with the vault's stored Argon2id
    /// parameters and tries to unwrap the data key; the result must also match
    /// the key this vault was opened with. Wrong password → [`Error::WrongPassword`].
    pub fn verify_password(&self, password: &str) -> Result<()> {
        let k = self.bundle.unlock(password)?;
        // Constant-time comparison of the two 32-byte keys.
        let same = k
            .as_bytes()
            .iter()
            .zip(self.key.as_bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
            && k.as_bytes().len() == self.key.as_bytes().len();
        if !same {
            return Err(Error::WrongPassword);
        }
        Ok(())
    }

    /// Delete a **closed** local vault file together with its SQLite side files
    /// (`-wal`, `-shm`, `-journal`) if they exist. Missing side files are fine.
    /// The caller must make sure no [`Vault`] still has the file open and that
    /// the path really is a vault file in the app's vault folder.
    pub fn delete_closed_vault_file(path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if path.extension().and_then(|e| e.to_str()) != Some("vault") {
            return Err(Error::Invalid("not a vault file".into()));
        }
        remove_if_present(path)?;
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut side = path.as_os_str().to_os_string();
            side.push(suffix);
            remove_if_present(Path::new(&side))?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------ password

    /// Re-wrap the data key under a new master password (records untouched).
    pub fn change_password(&mut self, old: &str, new: &str) -> Result<()> {
        let k = self.bundle.unlock(old)?;
        if k.as_bytes() != self.key.as_bytes() {
            return Err(Error::WrongPassword);
        }
        let bundle = KeyBundle::create(
            &self.vault_id,
            new,
            KdfParams::with_cost(
                self.bundle.kdf.m_cost,
                self.bundle.kdf.t_cost,
                self.bundle.kdf.p_cost,
            ),
            &self.key,
        )?;
        self.conn.execute(
            "UPDATE header SET keybundle = ?1 WHERE id = 1",
            params![serde_json::to_string(&bundle)?],
        )?;
        self.bundle = bundle;
        self.del_local("keyring_pushed")?;
        Ok(())
    }

    // ------------------------------------------------------------------ invite adoption

    /// Adopt a server-minted sync invite on a vault that has **never been
    /// synced**: the vault takes the invite's `vault_id`, stores the server URL
    /// and token, and queues every record (contacts, trash, tombstones, vault
    /// metadata) plus the key bundle for the very first push.
    ///
    /// `vault_id` is bound into the key bundle, every record ciphertext, every
    /// tombstone and the stored sync settings as AEAD associated data, so a
    /// plain header update would make the vault unreadable. Adoption therefore
    /// re-seals everything under the new id inside **one SQLite transaction**
    /// (all-or-nothing) and needs the master password to re-wrap the data key.
    /// A second device that joins the new `vault_id` with the same password
    /// then decrypts everything exactly like any other synced vault.
    ///
    /// Refuses when sync is already configured or has run, so an active synced
    /// vault is never silently re-homed.
    pub fn adopt_sync_invite(&mut self, invite: &SyncInvite, password: &str) -> Result<()> {
        if self.sync_config()?.is_some() || self.last_seq()? > 0 {
            return Err(Error::Invalid(
                "This vault is already connected to a sync server. Disconnect it first, or create a new vault to use this invite.".into(),
            ));
        }
        let cfg = invite.sync_config();
        validate_server_url(&cfg.server_url)?;
        let token = sanitize_sync_token(&cfg.token)?;
        if !valid_vault_id(&invite.vault_id) {
            return Err(Error::Invalid("invalid vault id".into()));
        }
        // The password must really be this vault's (it re-wraps the data key).
        let k = self.bundle.unlock(password)?;
        if k.as_bytes() != self.key.as_bytes() {
            return Err(Error::WrongPassword);
        }
        let old_id = self.vault_id.clone();
        let new_id = invite.vault_id.clone();

        // Re-seal everything in memory first, so a failure changes nothing.
        let rows: Vec<(String, bool, Vec<u8>)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT record_id, deleted, ciphertext FROM records")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0, r.get(2)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let mut resealed: Vec<(String, Vec<u8>)> = Vec::with_capacity(rows.len());
        for (id, deleted, ct) in rows {
            let new_ct = if deleted {
                if !crypto::verify_tombstone(&self.key, &old_id, &id, &ct) {
                    return Err(Error::Invalid(format!(
                        "record {id} failed verification; refusing to re-home this vault"
                    )));
                }
                crypto::seal_tombstone(&self.key, &new_id, &id)?
            } else {
                let plain = crypto::decrypt(&self.key, &ct, &crypto::record_aad(&old_id, &id))?;
                crypto::encrypt(&self.key, &plain, &crypto::record_aad(&new_id, &id))?
            };
            resealed.push((id, new_ct));
        }
        let bundle = KeyBundle::create(
            &new_id,
            password,
            KdfParams::with_cost(
                self.bundle.kdf.m_cost,
                self.bundle.kdf.t_cost,
                self.bundle.kdf.p_cost,
            ),
            &self.key,
        )?;
        let cfg_plain = Zeroizing::new(serde_json::to_vec(&SyncConfig {
            server_url: cfg.server_url,
            token,
        })?);
        let cfg_ct = crypto::encrypt(
            &self.key,
            &cfg_plain,
            &crypto::record_aad(&new_id, "__sync_config__"),
        )?;
        let bundle_json = serde_json::to_string(&bundle)?;

        self.conn.execute_batch("BEGIN")?;
        let res = (|| -> Result<()> {
            for (id, ct) in &resealed {
                // base = NULL, dirty = 1: the first sync pushes every record.
                self.conn.execute(
                    "UPDATE records SET ciphertext = ?1, base = NULL, dirty = 1 WHERE record_id = ?2",
                    params![ct, id],
                )?;
            }
            self.conn.execute(
                "UPDATE header SET vault_id = ?1, keybundle = ?2 WHERE id = 1",
                params![new_id, bundle_json],
            )?;
            self.conn.execute(
                "DELETE FROM local_state WHERE key IN ('last_seq', 'keyring_pushed', 'remote_keybundle')",
                [],
            )?;
            self.set_local("sync_config", &cfg_ct)
        })();
        match res {
            Ok(()) => self.conn.execute_batch("COMMIT")?,
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        self.vault_id = new_id;
        self.bundle = bundle;
        Ok(())
    }

    // ------------------------------------------------------------------ local state

    fn get_local(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM local_state WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }
    fn set_local(&self, key: &str, value: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO local_state (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }
    fn del_local(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM local_state WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Sync server URL + token, encrypted with the vault key.
    pub fn sync_config(&self) -> Result<Option<SyncConfig>> {
        match self.get_local("sync_config")? {
            None => Ok(None),
            Some(ct) => {
                let plain = crypto::decrypt(
                    &self.key,
                    &ct,
                    &crypto::record_aad(&self.vault_id, "__sync_config__"),
                )?;
                Ok(Some(serde_json::from_slice(&plain)?))
            }
        }
    }

    pub fn set_sync_config(&mut self, cfg: &SyncConfig) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(cfg)?);
        let ct = crypto::encrypt(
            &self.key,
            &plain,
            &crypto::record_aad(&self.vault_id, "__sync_config__"),
        )?;
        self.set_local("sync_config", &ct)
    }

    /// Sync role of this vault on this device. Missing / unreadable values
    /// (older vault files) default to [`SyncRole::Owner`].
    pub fn sync_role(&self) -> Result<SyncRole> {
        let Some(ct) = self.get_local("sync_role")? else {
            return Ok(SyncRole::Owner);
        };
        let parsed = crypto::decrypt(
            &self.key,
            &ct,
            &crypto::record_aad(&self.vault_id, "__sync_role__"),
        )
        .ok()
        .and_then(|plain| serde_json::from_slice::<SyncRole>(&plain).ok());
        Ok(parsed.unwrap_or(SyncRole::Owner))
    }

    /// Persist the sync role (encrypted with the vault key, never synced).
    pub fn set_sync_role(&mut self, role: SyncRole) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(&role)?);
        let ct = crypto::encrypt(
            &self.key,
            &plain,
            &crypto::record_aad(&self.vault_id, "__sync_role__"),
        )?;
        self.set_local("sync_role", &ct)
    }

    /// Member vaults cannot bulk-export, back up, or copy themselves.
    pub fn require_owner_extract(&self, action: &str) -> Result<()> {
        if self.sync_role()?.is_member() {
            Err(Error::MemberRestricted(format!(
                "A shared member vault cannot {action} its contacts."
            )))
        } else {
            Ok(())
        }
    }

    /// Lock settings for this vault on this device (encrypted with the vault
    /// key, never synced). Missing or unreadable settings (for example after
    /// the vault adopted a new id) fall back to the defaults: daily lock.
    pub fn lock_settings(&self) -> Result<LockSettings> {
        let Some(ct) = self.get_local("lock_settings")? else {
            return Ok(LockSettings::default());
        };
        let parsed = crypto::decrypt(
            &self.key,
            &ct,
            &crypto::record_aad(&self.vault_id, "__lock_settings__"),
        )
        .ok()
        .and_then(|plain| serde_json::from_slice::<LockSettings>(&plain).ok());
        Ok(parsed.unwrap_or_default().clamped())
    }

    /// Store the lock settings (minutes clamped to 1..=240); returns what was stored.
    pub fn set_lock_settings(&mut self, settings: &LockSettings) -> Result<LockSettings> {
        let s = settings.clamped();
        let plain = Zeroizing::new(serde_json::to_vec(&s)?);
        let ct = crypto::encrypt(
            &self.key,
            &plain,
            &crypto::record_aad(&self.vault_id, "__lock_settings__"),
        )?;
        self.set_local("lock_settings", &ct)?;
        Ok(s)
    }

    pub fn last_seq(&self) -> Result<i64> {
        Ok(self
            .get_local("last_seq")?
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0))
    }

    pub fn set_last_seq(&mut self, seq: i64) -> Result<()> {
        self.set_local("last_seq", seq.to_string().as_bytes())
    }

    /// How many server records the most recent completed sync had to reject
    /// (failed authentication / decryption). `0` when the last sync was clean.
    pub fn last_sync_rejected(&self) -> Result<usize> {
        Ok(self
            .get_local("sync_rejected")?
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0))
    }

    pub fn set_last_sync_rejected(&mut self, n: usize) -> Result<()> {
        self.set_local("sync_rejected", n.to_string().as_bytes())
    }

    // ------------------------------------------------------------------ sync plumbing

    /// Envelopes for every locally changed record (plus the key bundle once).
    pub fn pending_envelopes(&self) -> Result<Vec<Envelope>> {
        let mut stmt = self.conn.prepare(
            "SELECT record_id, updated_at, device_id, deleted, ciphertext FROM records WHERE dirty = 1 ORDER BY updated_at",
        )?;
        let mut out: Vec<Envelope> = stmt
            .query_map([], |r| {
                Ok(Envelope {
                    record_id: r.get(0)?,
                    updated_at: r.get(1)?,
                    device_id: r.get(2)?,
                    deleted: r.get::<_, i64>(3)? != 0,
                    ciphertext: crypto::b64(&r.get::<_, Vec<u8>>(4)?),
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        // A locally damaged record must not overwrite the good copy on the server.
        out.retain(|e| {
            !self
                .quarantined
                .iter()
                .any(|q| q.unreadable && q.id == e.record_id)
        });
        if self.get_local("keyring_pushed")?.is_none() {
            out.insert(
                0,
                Envelope {
                    record_id: KEYRING_RECORD_ID.into(),
                    updated_at: now_ms(),
                    device_id: self.device_id.clone(),
                    deleted: false,
                    ciphertext: crypto::b64(serde_json::to_string(&self.bundle)?.as_bytes()),
                },
            );
        }
        Ok(out)
    }

    /// Mark envelopes as successfully pushed: they become the new sync base.
    pub fn mark_pushed(&mut self, envs: &[Envelope]) -> Result<()> {
        self.conn.execute_batch("BEGIN")?;
        for e in envs {
            if e.record_id == KEYRING_RECORD_ID {
                self.set_local("keyring_pushed", b"1")?;
                continue;
            }
            let ct = crypto::unb64(&e.ciphertext)?;
            self.conn.execute(
                "UPDATE records SET dirty = 0, base = ciphertext
                 WHERE record_id = ?1 AND ciphertext = ?2 AND updated_at = ?3",
                params![e.record_id, ct, e.updated_at],
            )?;
        }
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    /// Apply envelopes pulled from the server (in `seq` order).
    pub fn apply_remote(&mut self, envs: &[Envelope]) -> Result<ApplyReport> {
        let mut rep = ApplyReport::default();
        self.conn.execute_batch("BEGIN")?;
        let res = (|| -> Result<()> {
            for (i, e) in envs.iter().enumerate() {
                let before = rep.rejected;
                self.apply_one(e, &mut rep)?;
                if rep.rejected > before && rep.first_rejected.is_none() {
                    rep.first_rejected = Some(i);
                }
            }
            Ok(())
        })();
        match res {
            Ok(()) => self.conn.execute_batch("COMMIT")?,
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        self.reload()?;
        Ok(rep)
    }

    fn apply_one(&mut self, e: &Envelope, rep: &mut ApplyReport) -> Result<()> {
        if e.record_id == KEYRING_RECORD_ID {
            // Somebody already published the key bundle; don't push ours again.
            if let Ok(bytes) = crypto::unb64(&e.ciphertext) {
                if let Ok(kb) = serde_json::from_slice::<KeyBundle>(&bytes) {
                    if kb.vault_id == self.vault_id {
                        if kb == self.bundle {
                            self.set_local("keyring_pushed", b"1")?;
                        } else {
                            // Password changed on another device (or ours is newer and
                            // not yet pushed). Keep the remote bundle for reference.
                            self.set_local("remote_keybundle", &bytes)?;
                        }
                    }
                }
            }
            return Ok(());
        }
        let Ok(remote_ct) = crypto::unb64(&e.ciphertext) else {
            rep.rejected += 1;
            return Ok(());
        };
        // Authenticate before accepting anything (rejects tampered / foreign
        // data). Deletions must carry a sealed tombstone too, otherwise the
        // server could erase records just by flipping `deleted`.
        let remote_val = if e.deleted {
            if !crypto::verify_tombstone(&self.key, &self.vault_id, &e.record_id, &remote_ct) {
                rep.rejected += 1;
                return Ok(());
            }
            None
        } else {
            match self.decrypt_value(&e.record_id, &remote_ct) {
                Ok(v) => Some(v),
                Err(_) => {
                    rep.rejected += 1;
                    return Ok(());
                }
            }
        };
        let local = self.row(&e.record_id)?;
        let take_remote = |me: &Self| -> Result<()> {
            me.write_row(
                &e.record_id,
                e.updated_at,
                &e.device_id,
                e.deleted,
                &remote_ct,
                if e.deleted { None } else { Some(&remote_ct) },
                false,
            )
        };
        let Some(local) = local else {
            take_remote(self)?;
            rep.applied += 1;
            return Ok(());
        };
        if !local.dirty {
            if local.ciphertext != remote_ct || local.deleted != e.deleted {
                take_remote(self)?;
                rep.applied += 1;
            }
            return Ok(());
        }
        // ---- local has unsynced changes ----
        if !e.deleted && local.base.as_deref() == Some(remote_ct.as_slice()) {
            return Ok(()); // remote is our own already-known base
        }
        match (local.deleted, remote_val) {
            (true, None) => {
                // both deleted
                take_remote(self)?;
                rep.applied += 1;
            }
            (true, Some(_)) => {
                // we deleted, they edited → keep their edit (never lose data)
                take_remote(self)?;
                rep.applied += 1;
                rep.conflicts += 1;
            }
            (false, None) => {
                // they deleted, we edited → keep ours (stays dirty, will be re-pushed)
                rep.conflicts += 1;
            }
            (false, Some(remote_val)) => {
                let Ok(local_val) = self.decrypt_value(&e.record_id, &local.ciphertext) else {
                    // Our own copy is damaged (quarantined) and can't be merged:
                    // the authenticated remote version is the only good one left.
                    take_remote(self)?;
                    rep.applied += 1;
                    return Ok(());
                };
                let base_val = match &local.base {
                    Some(b) if !b.is_empty() => self.decrypt_value(&e.record_id, b).ok(),
                    _ => None,
                };
                let (lk, ld) = split_payload(&local_val);
                let (rk, rd) = split_payload(&remote_val);
                if lk != rk {
                    return Err(Error::Invalid("record kind mismatch".into()));
                }
                let bd = base_val.as_ref().map(|b| split_payload(b).1);
                let out = merge::merge_records(
                    bd.as_ref(),
                    &ld,
                    Version {
                        updated_at: local.updated_at,
                        device_id: &local.device_id,
                    },
                    &rd,
                    Version {
                        updated_at: e.updated_at,
                        device_id: &e.device_id,
                    },
                );
                rep.merged += 1;
                rep.conflicts += out.conflicts;
                if merge::content_eq(&out.merged, &rd) {
                    take_remote(self)?;
                } else {
                    let payload: RecordPayload = serde_json::from_value(
                        serde_json::json!({"kind": lk, "data": out.merged}),
                    )?;
                    let ts = out.merged["updated_at"].as_i64().unwrap_or(e.updated_at);
                    let dev = out.merged["device_id"]
                        .as_str()
                        .unwrap_or(&e.device_id)
                        .to_string();
                    let ct = self.encrypt_payload(&e.record_id, &payload)?;
                    self.write_row(&e.record_id, ts, &dev, false, &ct, Some(&remote_ct), true)?;
                }
                if let Some(copy) = out.conflict_copy {
                    let copy_id = copy["id"].as_str().unwrap_or_default().to_string();
                    if self.row(&copy_id)?.is_none() {
                        let payload: RecordPayload =
                            serde_json::from_value(serde_json::json!({"kind": lk, "data": copy}))?;
                        let (ts, dev) = match &payload {
                            RecordPayload::Contact(c) => (c.updated_at, c.device_id.clone()),
                            RecordPayload::Meta(m) => (m.updated_at, m.device_id.clone()),
                            RecordPayload::VaultLink(l) => (l.updated_at, l.device_id.clone()),
                            RecordPayload::Unknown { .. } => (e.updated_at, e.device_id.clone()),
                        };
                        if matches!(payload, RecordPayload::Contact(_)) {
                            let ct = self.encrypt_payload(&copy_id, &payload)?;
                            self.write_row(&copy_id, ts, &dev, false, &ct, None, true)?;
                            rep.conflict_copies += 1;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Raw ciphertexts as stored on disk (for tests / diagnostics).
    pub fn raw_record_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM records", [], |r| r.get(0))?)
    }

    // ------------------------------------------------------------------ linked vaults

    /// Links stored in this vault, sorted by display name.
    pub fn links(&self) -> Vec<VaultLink> {
        let mut out: Vec<VaultLink> = self.links.values().cloned().collect();
        out.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
                .then_with(|| a.target_vault_id.cmp(&b.target_vault_id))
        });
        out
    }

    pub fn link(&self, target_vault_id: &str) -> Option<&VaultLink> {
        self.links.get(target_vault_id)
    }

    /// Wrap `dek` (a linked vault's data key) with this vault's data key.
    /// The result is useless without this vault being unlocked.
    pub fn wrap_linked_key(&self, target_vault_id: &str, dek: &[u8]) -> Result<String> {
        let record_id = link_record_id(target_vault_id);
        let aad = linked_key_aad(&self.vault_id, target_vault_id, &record_id);
        let ct = crypto::encrypt(&self.key, dek, &aad)?;
        Ok(crypto::b64(&ct))
    }

    /// Unwrap a linked vault's data key. Fails if the wrap is damaged or was
    /// made for a different vault / record.
    pub fn unwrap_linked_key(&self, link: &VaultLink) -> Result<Zeroizing<Vec<u8>>> {
        let record_id = link_record_id(&link.target_vault_id);
        let aad = linked_key_aad(&self.vault_id, &link.target_vault_id, &record_id);
        let ct = crypto::unb64(&link.wrapped_key)?;
        crypto::decrypt(&self.key, &ct, &aad)
    }

    /// Create or replace the link to `target_vault_id`.
    pub fn put_link(&mut self, mut link: VaultLink) -> Result<VaultLink> {
        if link.target_vault_id.is_empty() {
            return Err(Error::Invalid("linked vault id is missing".into()));
        }
        if link.target_vault_id == self.vault_id {
            return Err(Error::Invalid("a vault cannot be linked to itself".into()));
        }
        if link.wrapped_key.is_empty() {
            return Err(Error::Invalid("linked vault key is missing".into()));
        }
        let record_id = link_record_id(&link.target_vault_id);
        let ts = self.next_timestamp(&record_id)?;
        if link.linked_at == 0 {
            link.linked_at = ts;
        }
        link.updated_at = ts;
        link.device_id = self.device_id.clone();
        self.store_local(&record_id, &RecordPayload::VaultLink(link.clone()), ts)?;
        self.links
            .insert(link.target_vault_id.clone(), link.clone());
        Ok(link)
    }

    /// Remove the inline view of a linked vault. Neither vault nor any
    /// contact is deleted.
    pub fn remove_link(&mut self, target_vault_id: &str) -> Result<()> {
        let record_id = link_record_id(target_vault_id);
        if self.links.remove(target_vault_id).is_none() && self.row(&record_id)?.is_none() {
            return Err(Error::NotFound(target_vault_id.into()));
        }
        if self.row(&record_id)?.is_some() {
            self.delete_contact(&record_id)?;
        }
        Ok(())
    }

    /// Raw ciphertext of one stored record (tests: prove keys are not on disk).
    pub fn raw_ciphertext(&self, record_id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.row(record_id)?.map(|r| r.ciphertext))
    }
}

fn linked_key_aad(main_vault_id: &str, target_vault_id: &str, record_id: &str) -> Vec<u8> {
    format!("rcontact-linked-key-v1|{main_vault_id}|{target_vault_id}|{record_id}").into_bytes()
}

fn split_payload(v: &Value) -> (String, Value) {
    (
        v.get("kind")
            .and_then(|k| k.as_str())
            .unwrap_or_default()
            .to_string(),
        v.get("data").cloned().unwrap_or(Value::Null),
    )
}

pub fn default_custom_labels() -> Vec<String> {
    (1..=4).map(|i| format!("Custom{i}")).collect()
}

fn remove_if_present(p: &Path) -> Result<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod delete_tests {
    use super::*;

    fn make(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        Vault::create_with_kdf(&p, "Test", "correct horse", KdfParams::insecure_for_tests())
            .unwrap();
        p
    }

    #[test]
    fn verify_password_accepts_right_and_rejects_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let p = make(dir.path(), "a.vault");
        let mut v = Vault::open(&p, "correct horse").unwrap();
        assert!(v.verify_password("correct horse").is_ok());
        assert!(matches!(
            v.verify_password("wrong horse"),
            Err(Error::WrongPassword)
        ));
        assert!(matches!(v.verify_password(""), Err(Error::WrongPassword)));
        // After a password change only the new password verifies.
        v.change_password("correct horse", "new password").unwrap();
        assert!(v.verify_password("new password").is_ok());
        assert!(v.verify_password("correct horse").is_err());
    }

    #[test]
    fn verify_password_works_when_opened_with_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = make(dir.path(), "k.vault");
        let key = Vault::open(&p, "correct horse").unwrap().export_data_key();
        let v = Vault::open_with_key(&p, &key).unwrap();
        assert!(v.verify_password("correct horse").is_ok());
        assert!(v.verify_password("nope nope").is_err());
    }

    #[test]
    fn delete_removes_vault_and_side_files_only_after_right_password() {
        let dir = tempfile::tempdir().unwrap();
        let p = make(dir.path(), "d.vault");
        let side = |s: &str| {
            let mut o = p.as_os_str().to_os_string();
            o.push(s);
            PathBuf::from(o)
        };
        let other = make(dir.path(), "keep.vault");

        // Wrong password: nothing is deleted.
        {
            let v = Vault::open(&p, "correct horse").unwrap();
            assert!(v.verify_password("bad password").is_err());
            // A wrong password must stop here: the file is not touched.
        }
        // Pretend leftover side files exist (journal mode is DELETE, so SQLite
        // itself doesn't leave any behind).
        std::fs::write(side("-wal"), b"w").unwrap();
        std::fs::write(side("-shm"), b"s").unwrap();
        assert!(p.exists());
        assert!(side("-wal").exists());
        assert!(side("-shm").exists());

        // Right password: close, then delete file + side files.
        {
            let v = Vault::open(&p, "correct horse").unwrap();
            v.verify_password("correct horse").unwrap();
        }
        Vault::delete_closed_vault_file(&p).unwrap();
        assert!(!p.exists());
        assert!(!side("-wal").exists());
        assert!(!side("-shm").exists());
        assert!(other.exists(), "other vaults untouched");
        // Idempotent: deleting again is fine.
        Vault::delete_closed_vault_file(&p).unwrap();
    }

    #[test]
    fn delete_refuses_non_vault_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("notes.txt");
        std::fs::write(&p, b"hello").unwrap();
        assert!(Vault::delete_closed_vault_file(&p).is_err());
        assert!(p.exists());
    }
}

#[cfg(test)]
mod quarantine_tests {
    use super::*;

    const PW: &str = "correct horse";

    fn new_vault(dir: &Path) -> (PathBuf, String, String) {
        let p = dir.join("q.vault");
        let mut v =
            Vault::create_with_kdf(&p, "Home", PW, KdfParams::insecure_for_tests()).unwrap();
        let mut a = Contact::new();
        a.first_name = "Healthy".into();
        let a = v.upsert_contact(a).unwrap();
        let mut b = Contact::new();
        b.first_name = "Broken".into();
        let b = v.upsert_contact(b).unwrap();
        (p, a.id, b.id)
    }

    fn raw_ct(p: &Path, id: &str) -> Vec<u8> {
        let c = Connection::open(p).unwrap();
        c.query_row(
            "SELECT ciphertext FROM records WHERE record_id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn corrupted_ciphertext_is_quarantined_and_the_vault_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let (p, good, bad) = new_vault(dir.path());
        let garbage = vec![0xA5u8; 64];
        Connection::open(&p)
            .unwrap()
            .execute(
                "UPDATE records SET ciphertext = ?1 WHERE record_id = ?2",
                params![garbage, bad],
            )
            .unwrap();

        let mut v = Vault::open(&p, PW).expect("one bad row must not block opening");
        assert_eq!(v.meta().name, "Home");
        assert_eq!(v.contact_count(), 1);
        assert_eq!(v.get_contact(&good).unwrap().first_name, "Healthy");
        assert!(v.get_contact(&bad).is_none());
        let q = v.quarantined_records();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].id, bad);
        assert!(q[0].unreadable);
        assert_eq!(q[0].kind_hint, None);

        // Not pushed (it would overwrite the good copy on the server), not
        // editable or deletable, and left byte-for-byte as it was.
        assert!(v
            .pending_envelopes()
            .unwrap()
            .iter()
            .all(|e| e.record_id != bad));
        let mut overwrite = Contact::new();
        overwrite.id = bad.clone();
        assert!(v.upsert_contact(overwrite).is_err());
        assert!(v.delete_contact(&bad).is_err());
        // Healthy records stay fully usable.
        let mut g = v.get_contact(&good).unwrap().clone();
        g.last_name = "Still works".into();
        v.upsert_contact(g).unwrap();
        drop(v);
        assert_eq!(raw_ct(&p, &bad), garbage);
        let v = Vault::open(&p, PW).unwrap();
        assert_eq!(v.get_contact(&good).unwrap().last_name, "Still works");
        assert_eq!(v.quarantined_records().len(), 1);
    }

    #[test]
    fn unknown_record_kind_does_not_block_opening() {
        let dir = tempfile::tempdir().unwrap();
        let (p, good, other) = new_vault(dir.path());
        let future_id = "future-record-0001";
        let stored = {
            let v = Vault::open(&p, PW).unwrap();
            let payload = RecordPayload::Unknown {
                kind: "secure_note".into(),
                data: serde_json::json!({"title": "from a newer rContact"}),
            };
            let ct = v.encrypt_payload(future_id, &payload).unwrap();
            v.write_row(
                future_id,
                now_ms(),
                "other-device",
                false,
                &ct,
                Some(&ct),
                false,
            )
            .unwrap();
            ct
        };

        let mut v = Vault::open(&p, PW).expect("an unknown kind must not block opening");
        assert_eq!(v.contact_count(), 2);
        assert!(v.get_contact(&good).is_some());
        assert!(v.get_contact(&other).is_some());
        let q = v.quarantined_records();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].id, future_id);
        assert_eq!(q[0].kind_hint.as_deref(), Some("secure_note"));
        assert!(!q[0].unreadable);
        assert!(q[0].reason.contains("newer version"), "{}", q[0].reason);
        // Saving other records never touches it.
        let mut g = v.get_contact(&good).unwrap().clone();
        g.phone = "123".into();
        v.upsert_contact(g).unwrap();
        drop(v);
        assert_eq!(raw_ct(&p, future_id), stored);
    }
}
