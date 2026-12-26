use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("wrong password or corrupted vault")]
    WrongPassword,
    #[error("decryption failed (data tampered or wrong key)")]
    Decrypt,
    #[error("encryption failed")]
    Encrypt,
    #[error("key derivation failed: {0}")]
    Kdf(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid data: {0}")]
    Invalid(String),
    #[error("vault already exists: {0}")]
    AlreadyExists(String),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sync error: {0}")]
    Sync(String),
    #[error("sync not configured for this vault")]
    SyncNotConfigured,
    /// The vault sync token was revoked (HTTP 403 `token_revoked` or SSE).
    #[error("this vault sync token has been revoked")]
    TokenRevoked,
    /// The shared vault was wiped on the server (HTTP 410 `vault_wiped` or SSE).
    #[error("this shared vault was removed from the sync server")]
    VaultWiped {
        vault_id: Option<String>,
        wiped_at: Option<i64>,
    },
    /// A member-role vault refused a bulk export, backup, or move-out.
    #[error("{0}")]
    MemberRestricted(String),
}

impl Error {
    /// `true` when the server explicitly revoked this token or wiped the vault.
    /// Generic 401 / network failures are **not** access-loss signals.
    pub fn is_access_lost(&self) -> bool {
        matches!(self, Error::TokenRevoked | Error::VaultWiped { .. })
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // Never include URLs with tokens etc. – reqwest errors don't contain headers.
        Error::Sync(e.without_url().to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
