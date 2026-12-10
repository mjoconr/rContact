//! "Quick Unlock": keep a vault's data key in the operating system's credential
//! store so the vault can be opened without typing the master password.
//!
//! | Platform | Store | Extra gate |
//! |---|---|---|
//! | macOS   | login Keychain (`keyring` apple-native) | Keychain access control of the signed app; no Touch ID prompt yet |
//! | Windows | Credential Manager (`keyring` windows-native) | tied to the Windows user login; no Windows Hello prompt yet |
//! | Linux   | Secret Service (GNOME Keyring / KWallet) over D-Bus | none; gracefully unavailable when no keyring daemon runs |
//! | iOS     | not compiled in this build — see README for the planned Face ID hook | — |
//!
//! The key is stored **only** after the user turns Quick Unlock on (which
//! requires the master password) and is deleted as soon as it is turned off.
//! A small, non-secret marker file in the app data folder remembers which
//! vault ids have it enabled, so the lock screen can show the button without
//! touching the credential store.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Service name used in the OS credential store (desktop builds only).
#[cfg(desktop)]
pub const SERVICE: &str = "io.github.mjoconr.rcontact";

fn marker_path(dir: &Path) -> PathBuf {
    dir.join("quick_unlock.json")
}

/// Vault ids with Quick Unlock turned on (non-secret).
pub fn enabled_ids(dir: &Path) -> BTreeSet<String> {
    std::fs::read(marker_path(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn set_marker(dir: &Path, vault_id: &str, enabled: bool) -> Result<(), String> {
    let mut ids = enabled_ids(dir);
    if enabled {
        ids.insert(vault_id.to_string());
    } else {
        ids.remove(vault_id);
    }
    let json = serde_json::to_vec_pretty(&ids).map_err(|e| e.to_string())?;
    std::fs::write(marker_path(dir), json).map_err(|e| e.to_string())
}

/// Whether this build can use Quick Unlock at all.
pub fn supported() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux"
    ))
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod imp {
    use super::SERVICE;
    use zeroize::Zeroizing;

    fn entry(vault_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, &format!("vault-key:{vault_id}")).map_err(friendly)
    }

    fn friendly(e: keyring::Error) -> String {
        match e {
            keyring::Error::NoEntry => {
                "Quick Unlock key not found — please unlock with your master password.".into()
            }
            keyring::Error::PlatformFailure(_) | keyring::Error::NoStorageAccess(_) => {
                "The system keychain isn't available (on Linux, a Secret Service such as \
                 GNOME Keyring must be running)."
                    .into()
            }
            other => format!("System keychain error: {other}"),
        }
    }

    pub fn store(vault_id: &str, key: &[u8]) -> Result<(), String> {
        let encoded = Zeroizing::new(rcontact_core::crypto::b64(key));
        entry(vault_id)?.set_password(&encoded).map_err(friendly)
    }

    pub fn load(vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let s = Zeroizing::new(entry(vault_id)?.get_password().map_err(friendly)?);
        rcontact_core::crypto::unb64(&s)
            .map(Zeroizing::new)
            .map_err(|_| {
                "Stored Quick Unlock key is damaged — please turn Quick Unlock off and on again."
                    .into()
            })
    }

    pub fn delete(vault_id: &str) -> Result<(), String> {
        match entry(vault_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(friendly(e)),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    use zeroize::Zeroizing;

    const MSG: &str = "Quick Unlock isn't available in this build yet.";

    pub fn store(_vault_id: &str, _key: &[u8]) -> Result<(), String> {
        Err(MSG.into())
    }
    pub fn load(_vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        Err(MSG.into())
    }
    pub fn delete(_vault_id: &str) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::{delete, load, store};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_round_trip() {
        let d = tempfile::tempdir().unwrap();
        assert!(enabled_ids(d.path()).is_empty());
        set_marker(d.path(), "a", true).unwrap();
        set_marker(d.path(), "b", true).unwrap();
        set_marker(d.path(), "a", false).unwrap();
        let ids = enabled_ids(d.path());
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec!["b".to_string()]);
        let raw = std::fs::read_to_string(d.path().join("quick_unlock.json")).unwrap();
        assert!(!raw.contains("key"), "marker holds ids only");
    }

    /// Exercises the real OS store when one is available; on headless CI with
    /// no Secret Service it must fail gracefully (an error, not a panic).
    #[test]
    fn keychain_round_trip_or_graceful_error() {
        let id = format!("test-{}", uuid_like());
        match store(&id, &[9u8; 32]) {
            Ok(()) => {
                let k = load(&id).expect("load after store");
                assert_eq!(&k[..], &[9u8; 32]);
                delete(&id).unwrap();
                assert!(load(&id).is_err());
            }
            Err(msg) => assert!(!msg.is_empty()),
        }
        delete(&id).unwrap_or_default();
    }

    fn uuid_like() -> String {
        format!("{:x}", rcontact_core::now_ms())
    }
}
