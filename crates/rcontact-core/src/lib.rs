//! rContact core library.
//!
//! * [`model`]   – contact / credential / vault metadata types
//! * [`crypto`]  – Argon2id key derivation + XChaCha20-Poly1305 AEAD
//! * [`vault`]   – whole-vault encrypted SQLite storage (every field encrypted)
//! * [`search`]  – in-memory A–Z + full-text index (never indexes passwords)
//! * [`scanner`] – heuristic "password hidden in notes" detector
//! * [`merge`]   – deterministic 3-way record merge used by sync
//! * [`pairing`]  – "scan this QR code" setup payload for adding a device to a synced vault
//! * [`password`] – random-password and passphrase generator
//! * [`totp`]    – RFC 6238 two-factor codes
//! * [`lock`]    – daily / idle vault lock rules and per-device lock settings
//! * [`redact`]  – keeps login passwords out of contacts sent to the UI
//! * [`sync`]    – wire types + offline-first sync client for the rVaultSync server
//! * [`links`]   – linked shared vaults shown inline in the main contact list
//! * [`export`]  – bulk contact export (JSON / CSV / vCard), with member-vault rules

pub mod crypto;
pub mod error;
pub mod export;
pub mod links;
pub mod lock;
pub mod merge;
pub mod model;
pub mod pairing;
pub mod password;
pub mod redact;
pub mod scanner;
pub mod search;
pub mod sse;
pub mod sync;
pub mod totp;
pub mod vault;

pub use error::{Error, Result};
pub use model::*;
pub use vault::Vault;

/// Current time in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}
