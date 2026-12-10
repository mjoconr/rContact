//! Auto-update commands (desktop only).
//!
//! Updates are published as GitHub Release assets plus a signed `latest.json`
//! (see `.github/workflows/release.yml`). iOS builds are distributed through
//! TestFlight / the App Store, so on mobile these commands are harmless no-ops.

use serde::Serialize;
use tauri::AppHandle;

/// Result of [`check_for_update`]. Serialised with camelCase-free, snake_case
/// keys to match the rest of the UI types.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct UpdateStatus {
    /// An update newer than the running version exists and can be installed.
    pub available: bool,
    /// Updater signing key is set up in this build (`plugins.updater.pubkey`).
    pub configured: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    /// Version of the running app.
    pub current_version: String,
    /// Friendly text for the UI when there is nothing to install.
    pub message: Option<String>,
}

/// A usable minisign public key is non-empty and not an obvious placeholder.
#[cfg(desktop)]
pub fn pubkey_configured(pubkey: &str) -> bool {
    let k = pubkey.trim();
    !k.is_empty() && !k.to_ascii_uppercase().starts_with("REPLACE") && !k.starts_with('<')
}

#[cfg(desktop)]
const NOT_CONFIGURED: &str = "Auto-updates aren't configured in this dev build.";

#[cfg(desktop)]
fn configured_pubkey(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .is_some_and(pubkey_configured)
}

/// Version of the running app (from `tauri.conf.json` / `Cargo.toml`).
#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Ask the update server whether a newer version exists. Never installs anything.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<UpdateStatus, String> {
    let current_version = app.package_info().version.to_string();
    #[cfg(desktop)]
    {
        use tauri_plugin_updater::UpdaterExt;
        if !configured_pubkey(&app) {
            return Ok(UpdateStatus {
                current_version,
                message: Some(NOT_CONFIGURED.into()),
                ..Default::default()
            });
        }
        let updater = app
            .updater()
            .map_err(|e| format!("Could not start the update check: {e}"))?;
        return match updater.check().await {
            Ok(Some(u)) => Ok(UpdateStatus {
                available: true,
                configured: true,
                version: Some(u.version.clone()),
                notes: u.body.clone(),
                current_version,
                message: None,
            }),
            Ok(None) => Ok(UpdateStatus {
                configured: true,
                current_version,
                message: Some("You're on the latest version.".into()),
                ..Default::default()
            }),
            Err(e) => Err(format!("Couldn't check for updates: {e}")),
        };
    }
    #[cfg(not(desktop))]
    {
        let _ = &app;
        Ok(UpdateStatus {
            current_version,
            message: Some(
                "Updates for the iPhone app come through TestFlight / the App Store.".into(),
            ),
            ..Default::default()
        })
    }
}

/// Download, verify (minisign signature) and install the update, then relaunch.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_updater::UpdaterExt;
        if !configured_pubkey(&app) {
            return Err(NOT_CONFIGURED.into());
        }
        let updater = app
            .updater()
            .map_err(|e| format!("Could not start the update: {e}"))?;
        let Some(update) = updater
            .check()
            .await
            .map_err(|e| format!("Couldn't check for updates: {e}"))?
        else {
            return Err("You're already on the latest version.".into());
        };
        update
            .download_and_install(|_chunk, _total| {}, || {})
            .await
            .map_err(|e| format!("The update failed: {e}"))?;
        app.restart();
    }
    #[cfg(not(desktop))]
    {
        let _ = &app;
        Err("Updates for the iPhone app come through TestFlight / the App Store.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(desktop)]
    #[test]
    fn pubkey_detection() {
        assert!(!pubkey_configured(""));
        assert!(!pubkey_configured("   "));
        assert!(!pubkey_configured("REPLACE_WITH_PUBLIC_KEY"));
        assert!(!pubkey_configured("<paste key>"));
        assert!(pubkey_configured(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDEyMzQ="
        ));
    }

    #[test]
    fn status_serialises_for_the_ui() {
        let s = UpdateStatus {
            available: true,
            configured: true,
            version: Some("1.2.3".into()),
            ..Default::default()
        };
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["available"], true);
        assert_eq!(j["version"], "1.2.3");
        assert!(j["notes"].is_null());
    }
}
