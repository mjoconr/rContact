//! Automatic local wipe when the sync server revokes this token or wipes the vault.
//!
//! Only explicit `token_revoked` / `vault_wiped` signals trigger a wipe.
//! Generic 401, a mistyped token, or a network failure never delete a vault.

use std::path::PathBuf;

use rcontact_core::sync::{refresh_role, SyncClient};
use rcontact_core::Error;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::quick_unlock;
use crate::vaults;
use crate::{app_data, update_registry, vault_dir, AppState, CmdResult};

/// Prefix used so sync helpers can report access-loss without losing the vault id.
pub const ACCESS_LOST_PREFIX: &str = "ACCESS_LOST:";

/// Tauri event the UI listens to after a remote wipe.
pub const ACCESS_LOST_EVENT: &str = "vault-access-lost";

#[derive(Debug, Clone, Serialize)]
pub struct AccessLostNotice {
    pub vault_id: String,
    pub reason: String,
    /// True when the vault that was open as the main vault was removed.
    pub main: bool,
    pub message: String,
}

pub fn access_lost_tag(vault_id: &str, err: &Error) -> String {
    let reason = match err {
        Error::VaultWiped { .. } => "vault_wiped",
        _ => "token_revoked",
    };
    format!("{ACCESS_LOST_PREFIX}{reason}:{vault_id}")
}

pub fn parse_access_lost(msg: &str) -> Option<(String, String)> {
    let rest = msg.strip_prefix(ACCESS_LOST_PREFIX)?;
    let (reason, vault_id) = rest.split_once(':')?;
    if reason == "token_revoked" || reason == "vault_wiped" {
        Some((reason.to_string(), vault_id.to_string()))
    } else {
        None
    }
}

pub fn error_is_access_lost(msg: &str) -> bool {
    parse_access_lost(msg).is_some()
}

pub fn notice_text(reason: &str) -> String {
    if reason == "vault_wiped" {
        "This shared vault was remotely removed. The local copy on this device has been deleted."
            .into()
    } else {
        "Access to this shared vault was revoked. The local copy on this device has been deleted."
            .into()
    }
}

/// After a sync command failed, wipe if the error is an access-loss tag.
pub async fn wipe_after_sync_error(app: &AppHandle, err: &str) {
    if let Some((reason, vault_id)) = parse_access_lost(err) {
        wipe_vault_access(app, &vault_id, &reason).await;
    }
}

/// Close, unlink, drop Quick Unlock, delete the local file, and notify the UI.
pub async fn wipe_vault_access(app: &AppHandle, vault_id: &str, reason: &str) {
    let state = app.state::<AppState>();
    let message = notice_text(reason);

    let main_id = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string());
    let is_main = main_id.as_deref() == Some(vault_id);

    let path = resolve_path(app, &state, vault_id).await;

    if is_main {
        state.live.stop();
        if let Ok(data) = app_data(app) {
            let _ = quick_unlock::clear_all(&data, vault_id);
        }
        {
            let mut keys = state.share_keys.lock().await;
            keys.remove(vault_id);
            keys.clear();
        }
        // Drop every handle so SQLite closes the files.
        state.lock_all().await;
    } else {
        // Unlink from the open main vault (deletes the wrapped key).
        {
            let mut g = state.vault.lock().await;
            if let Some(main) = g.as_mut() {
                let _ = main.remove_link(vault_id);
            }
        }
        state.linked.lock().unwrap().remove(vault_id);
        state
            .link_notices
            .lock()
            .unwrap()
            .retain(|n| n.target_vault_id != vault_id);
        state.share_keys.lock().await.remove(vault_id);
        if let Ok(data) = app_data(app) {
            let _ = quick_unlock::clear_all(&data, vault_id);
        }
    }

    if let Some(path) = path {
        let list_key = vaults::key(&path);
        let _ = rcontact_core::Vault::delete_closed_vault_file(&path);
        let _ = update_registry(app, |r, _| vaults::forget_deleted(r, &list_key));
    }

    let _ = app.emit(
        ACCESS_LOST_EVENT,
        AccessLostNotice {
            vault_id: vault_id.to_string(),
            reason: reason.to_string(),
            main: is_main,
            message: message.clone(),
        },
    );
}

async fn resolve_path(app: &AppHandle, state: &AppState, vault_id: &str) -> Option<PathBuf> {
    {
        let g = state.vault.lock().await;
        if let Some(v) = g.as_ref() {
            if v.vault_id() == vault_id {
                return Some(v.path().to_path_buf());
            }
        }
    }
    {
        let linked = state.linked.lock().unwrap();
        if let Some(v) = linked.get(vault_id) {
            return Some(v.path().to_path_buf());
        }
    }
    if let Ok(files) = crate::linked_session::vault_files(app) {
        if let Some(p) = files.get(vault_id) {
            return Some(p.clone());
        }
    }
    let dir = vault_dir(app).ok()?;
    std::fs::read_dir(dir).ok()?.find_map(|e| {
        let p = e.ok()?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("vault") {
            return None;
        }
        rcontact_core::Vault::peek_vault_id(&p)
            .ok()
            .filter(|id| id == vault_id)
            .map(|_| p)
    })
}

/// `GET /status` for the open vault and every unlocked linked vault.
/// Access-loss wipes that vault. Network / 401 leave the vault open.
pub async fn check_open_vaults(app: &AppHandle, state: &AppState) -> CmdResult<()> {
    let main = {
        let g = state.vault.lock().await;
        g.as_ref().and_then(|v| {
            let cfg = v.sync_config().ok().flatten()?;
            Some((v.vault_id().to_string(), cfg))
        })
    };
    if let Some((vault_id, cfg)) = main {
        if let Ok(client) = SyncClient::from_config(&cfg) {
            let result = {
                let mut g = state.vault.lock().await;
                match g.as_mut() {
                    Some(v) if v.vault_id() == vault_id => refresh_role(v, &client).await,
                    _ => Ok(None),
                }
            };
            match result {
                Err(e) if e.is_access_lost() => {
                    let reason = if matches!(e, Error::VaultWiped { .. }) {
                        "vault_wiped"
                    } else {
                        "token_revoked"
                    };
                    wipe_vault_access(app, &vault_id, reason).await;
                    return Err(notice_text(reason));
                }
                Err(_) | Ok(_) => {}
            }
        }
    }

    let linked: Vec<(String, rcontact_core::vault::SyncConfig)> = {
        let linked = state.linked.lock().unwrap();
        linked
            .iter()
            .filter_map(|(id, v)| {
                let cfg = v.sync_config().ok().flatten()?;
                Some((id.clone(), cfg))
            })
            .collect()
    };
    for (vault_id, cfg) in linked {
        let Ok(client) = SyncClient::from_config(&cfg) else {
            continue;
        };
        let mut vault = { state.linked.lock().unwrap().remove(&vault_id) };
        let result = match vault.as_mut() {
            Some(v) => refresh_role(v, &client).await,
            None => Ok(None),
        };
        if let Some(v) = vault {
            state.linked.lock().unwrap().insert(vault_id.clone(), v);
        }
        if let Err(e) = result {
            if e.is_access_lost() {
                let reason = if matches!(e, Error::VaultWiped { .. }) {
                    "vault_wiped"
                } else {
                    "token_revoked"
                };
                wipe_vault_access(app, &vault_id, reason).await;
            }
        }
    }
    Ok(())
}

/// Map a command error, wiping first when it is an access-loss tag.
pub async fn map_sync_error(app: &AppHandle, err: String) -> String {
    if error_is_access_lost(&err) {
        wipe_after_sync_error(app, &err).await;
        if let Some((reason, _)) = parse_access_lost(&err) {
            return notice_text(&reason);
        }
    }
    err
}
