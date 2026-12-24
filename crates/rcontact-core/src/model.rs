//! Data model. Everything in these structs is encrypted at rest and in sync.

use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// A labelled value, e.g. `("Mobile", "0412 345 678")`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
pub struct LabeledValue {
    pub label: String,
    pub value: String,
    /// Phone extension (METZ `metavalues` subfield 2024). Omitted from JSON when
    /// empty, so vaults written by earlier versions round-trip unchanged.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ext: String,
}

impl LabeledValue {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            ext: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
pub struct Address {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub zip: String,
    #[serde(default)]
    pub country: String,
}

impl Address {
    pub fn is_empty(&self) -> bool {
        self.street.is_empty()
            && self.city.is_empty()
            && self.state.is_empty()
            && self.zip.is_empty()
            && self.country.is_empty()
    }
    pub fn one_line(&self) -> String {
        [
            &self.street,
            &self.city,
            &self.state,
            &self.zip,
            &self.country,
        ]
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.replace(['\r', '\n'], " "))
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// METZ `contacts` table row (call / activity log).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Zeroize)]
pub struct CallLogEntry {
    #[serde(default)]
    pub contact_by: String,
    #[serde(default)]
    pub scheduled: String,
    #[serde(default)]
    pub completed: String,
    #[serde(default)]
    pub contact_type: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub flags: i64,
    #[serde(default)]
    pub notes: String,
}

/// A previous password of a login, kept so an accidental change can be undone.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct PasswordHistoryEntry {
    #[serde(default)]
    pub password: String,
    /// When this password stopped being the current one (ms since epoch).
    #[serde(default)]
    pub changed_at: i64,
}

impl std::fmt::Debug for PasswordHistoryEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordHistoryEntry")
            .field("password", &"<redacted>")
            .field("changed_at", &self.changed_at)
            .finish()
    }
}

/// Maximum number of previous passwords kept per login.
pub const PASSWORD_HISTORY_CAP: usize = 20;

/// A saved login. Password is zeroized on drop.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CredentialEntry {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    /// Where it came from, e.g. `"note1"` when extracted by the scanner.
    #[serde(default)]
    pub source: String,
    /// Base32 TOTP secret or `otpauth://` URI (empty = 2FA codes off).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub totp_secret: String,
    /// Previous passwords, oldest first (capped at [`PASSWORD_HISTORY_CAP`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub password_history: Vec<PasswordHistoryEntry>,
}

impl CredentialEntry {
    /// New login with a fresh id.
    pub fn new(label: &str, url: &str, username: &str, password: &str) -> Self {
        let now = crate::now_ms();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            label: label.into(),
            url: url.into(),
            username: username.into(),
            password: password.into(),
            notes: String::new(),
            created_at: now,
            updated_at: now,
            source: String::new(),
            totp_secret: String::new(),
            password_history: Vec::new(),
        }
    }

    /// Record `previous` as an old password (non-empty, deduplicated against
    /// the most recent entry, capped at [`PASSWORD_HISTORY_CAP`]).
    pub fn push_history(&mut self, previous: &str, changed_at: i64) {
        if previous.is_empty() || previous == self.password {
            return;
        }
        if self
            .password_history
            .last()
            .is_some_and(|h| h.password == previous)
        {
            return;
        }
        self.password_history.push(PasswordHistoryEntry {
            password: previous.to_string(),
            changed_at,
        });
        let extra = self
            .password_history
            .len()
            .saturating_sub(PASSWORD_HISTORY_CAP);
        if extra > 0 {
            self.password_history.drain(..extra);
        }
    }
}

impl std::fmt::Debug for CredentialEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialEntry")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("url", &self.url)
            .field("username", &"<redacted>")
            .field("password", &"<redacted>")
            .field("totp_secret", &"<redacted>")
            .field("password_history", &self.password_history.len())
            .finish()
    }
}

/// Link from a contact to its shared copy in another vault ("Share to Company").
///
/// The copy is a separate record encrypted under the *target* vault's key; no
/// key material is ever shared between vaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize)]
#[serde(default)]
pub struct SharedRecordLink {
    pub target_vault_id: String,
    pub target_vault_name: String,
    pub target_record_id: String,
    pub shared_at: i64,
    pub include_notes: bool,
    pub include_logins: bool,
}

/// One contact card (METZ `main` row + its `metavalues` + call log + logins).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Zeroize)]
#[serde(default)]
pub struct Contact {
    pub id: String,
    /// METZ `main.contactid` (REAL) when imported.
    pub legacy_id: Option<f64>,
    pub row_num: Option<i64>,
    pub created: String,
    pub created_by: String,
    pub modified: String,
    pub modified_by: String,

    pub salutation: String,
    pub prefix: String,
    pub first_name: String,
    pub middle_name: String,
    pub last_name: String,
    pub suffix: String,
    pub title: String,
    pub company: String,
    pub department: String,

    /// Primary address (METZ `main.street/city/state/zip/country`).
    pub address: Address,
    pub phone: String,
    pub phone_ext: String,
    pub phone_type: String,
    pub fax: String,
    pub email: String,
    pub email_type: String,
    pub email_flags: i64,
    pub flags: i64,

    /// `custom1`..`custom4` – labels live in [`VaultMeta::custom_labels`].
    pub custom: Vec<String>,
    pub note1: String,
    pub note2: String,

    pub categories: Vec<String>,
    pub phones: Vec<LabeledValue>,
    pub emails: Vec<LabeledValue>,
    pub addresses: Vec<Address>,
    pub dates: Vec<LabeledValue>,
    pub websites: Vec<LabeledValue>,
    /// Any METZ dynamic field we could not map to a known group.
    pub extra_fields: Vec<LabeledValue>,
    pub call_log: Vec<CallLogEntry>,
    pub credentials: Vec<CredentialEntry>,

    /// If this record is a sync conflict copy, the id of the original.
    pub conflict_of: Option<String>,

    /// Shared copies of this contact in other vaults.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_links: Vec<SharedRecordLink>,

    /// When the contact was moved to *Recently Deleted* (ms since epoch).
    /// `None` = active. Lives inside the encrypted record, so the trash state
    /// syncs between devices with no server or protocol change; vaults written
    /// by older versions simply never have the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<i64>,

    /// Runtime only: which vault this contact was loaded from. Never stored
    /// in the encrypted record (stripped on save). Lets the UI tell contacts
    /// from linked vaults apart even if two vaults ever reused an id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vault_id: String,

    // --- sync metadata (also stored in clear in the envelope header) ---
    pub updated_at: i64,
    pub device_id: String,
}

impl Contact {
    pub fn new() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            custom: vec![String::new(); 4],
            ..Default::default()
        }
    }

    /// Display name: "Last, First" or company.
    pub fn display_name(&self) -> String {
        let person = match (self.last_name.trim(), self.first_name.trim()) {
            ("", "") => String::new(),
            (l, "") => l.to_string(),
            ("", f) => f.to_string(),
            (l, f) => format!("{l}, {f}"),
        };
        if person.is_empty() {
            self.company.trim().to_string()
        } else {
            person
        }
    }

    /// The key used for A–Z filtering & sorting: the company name (ignoring case),
    /// or, when the contact has no company, the last name, else the first name.
    pub fn sort_key(&self) -> String {
        for s in [&self.company, &self.last_name, &self.first_name] {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_lowercase();
            }
        }
        String::new()
    }

    /// `true` while the contact sits in *Recently Deleted*.
    pub fn is_trashed(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn website(&self) -> Option<&str> {
        self.websites.first().map(|w| w.value.as_str())
    }
}

/// Vault-wide metadata (also encrypted).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultMeta {
    pub name: String,
    pub description: String,
    /// Labels for `custom1`..`custom4`.
    pub custom_labels: Vec<String>,
    /// e.g. `"METZPHO v800 import of Home.MDB"`.
    pub source: String,
    pub updated_at: i64,
    pub device_id: String,
}

/// A link from this vault to another vault on the user's devices.
///
/// The linked vault's data key is stored **wrapped** (encrypted with this
/// vault's own data key). The record itself is encrypted like every other
/// vault record, so the wrapped key never sits in plaintext on disk and the
/// main vault's key is never given to the linked vault.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, zeroize::Zeroize)]
#[serde(default)]
pub struct VaultLink {
    pub target_vault_id: String,
    pub display_name: String,
    /// Base64 of the linked vault's data key, encrypted with this vault's key.
    pub wrapped_key: String,
    pub linked_at: i64,
    pub updated_at: i64,
    pub device_id: String,
}

impl std::fmt::Debug for VaultLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultLink")
            .field("target_vault_id", &self.target_vault_id)
            .field("display_name", &self.display_name)
            .field("wrapped_key", &"<redacted>")
            .field("linked_at", &self.linked_at)
            .finish()
    }
}

/// Record id of the link to `target_vault_id`. Deterministic so two devices
/// that link the same vault update one record instead of creating duplicates.
pub fn link_record_id(target_vault_id: &str) -> String {
    format!("__link__{target_vault_id}")
}

/// What is stored (encrypted) in one vault record.
///
/// On the wire this is `{"kind": "<kind>", "data": {...}}`. Kinds this
/// version does not know (added by a newer rContact on another device) are
/// kept as [`RecordPayload::Unknown`] with their raw JSON, so they neither
/// block opening the vault nor get lost when they are written back.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum RecordPayload {
    Contact(Contact),
    Meta(VaultMeta),
    VaultLink(VaultLink),
    /// A record kind this version of rContact does not understand.
    Unknown {
        kind: String,
        data: serde_json::Value,
    },
}

impl RecordPayload {
    /// The wire `kind` of this record.
    pub fn kind(&self) -> &str {
        match self {
            Self::Contact(_) => "contact",
            Self::Meta(_) => "meta",
            Self::VaultLink(_) => "vault_link",
            Self::Unknown { kind, .. } => kind,
        }
    }
}

impl Serialize for RecordPayload {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a, T: Serialize> {
            kind: &'a str,
            data: &'a T,
        }
        match self {
            Self::Contact(c) => Wire {
                kind: "contact",
                data: c,
            }
            .serialize(s),
            Self::Meta(m) => Wire {
                kind: "meta",
                data: m,
            }
            .serialize(s),
            Self::VaultLink(l) => Wire {
                kind: "vault_link",
                data: l,
            }
            .serialize(s),
            Self::Unknown { kind, data } => Wire { kind, data }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for RecordPayload {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        #[derive(Deserialize)]
        struct Wire {
            kind: String,
            #[serde(default)]
            data: serde_json::Value,
        }
        let w = Wire::deserialize(d)?;
        Ok(match w.kind.as_str() {
            "contact" => Self::Contact(serde_json::from_value(w.data).map_err(D::Error::custom)?),
            "meta" => Self::Meta(serde_json::from_value(w.data).map_err(D::Error::custom)?),
            "vault_link" => {
                Self::VaultLink(serde_json::from_value(w.data).map_err(D::Error::custom)?)
            }
            _ => Self::Unknown {
                kind: w.kind,
                data: w.data,
            },
        })
    }
}

/// Fixed record id of the vault meta record.
pub const META_RECORD_ID: &str = "__meta__";
/// Fixed record id of the (password-wrapped) key bundle pushed to the sync server.
pub const KEYRING_RECORD_ID: &str = "__keyring__";

#[cfg(test)]
mod record_payload_tests {
    use super::*;

    #[test]
    fn known_kinds_round_trip_in_the_same_wire_format() {
        let mut c = Contact::new();
        c.first_name = "Ada".into();
        let p = RecordPayload::Contact(c.clone());
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!(j["kind"], "contact");
        assert_eq!(j["data"]["first_name"], "Ada");
        assert_eq!(serde_json::from_value::<RecordPayload>(j).unwrap(), p);

        let m = RecordPayload::Meta(VaultMeta {
            name: "Home".into(),
            ..Default::default()
        });
        let j = serde_json::to_value(&m).unwrap();
        assert_eq!(j["kind"], "meta");
        assert_eq!(serde_json::from_value::<RecordPayload>(j).unwrap(), m);

        let l = RecordPayload::VaultLink(VaultLink {
            target_vault_id: "abc".into(),
            display_name: "Company Vault".into(),
            wrapped_key: "d3JhcHBlZA==".into(),
            ..Default::default()
        });
        let j = serde_json::to_value(&l).unwrap();
        assert_eq!(j["kind"], "vault_link");
        assert_eq!(serde_json::from_value::<RecordPayload>(j).unwrap(), l);
    }

    #[test]
    fn unknown_kinds_are_kept_verbatim() {
        let raw = serde_json::json!({"kind": "secure_note", "data": {"title": "x", "n": 3}});
        let p: RecordPayload = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(p.kind(), "secure_note");
        assert!(matches!(p, RecordPayload::Unknown { .. }));
        assert_eq!(serde_json::to_value(&p).unwrap(), raw);
    }

    #[test]
    fn a_broken_known_kind_is_still_an_error() {
        let raw = serde_json::json!({"kind": "contact", "data": {"first_name": 5}});
        assert!(serde_json::from_value::<RecordPayload>(raw).is_err());
        assert!(serde_json::from_value::<RecordPayload>(serde_json::json!({"data": {}})).is_err());
    }
}
