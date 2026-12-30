//! Creator-token provisioning, member invites, and owner sharing controls.

use std::path::{Path, PathBuf};

use rcontact_core::export::{export_contacts, ExportFormat};
use rcontact_core::sync::{self, CreateInviteRequest, InviteMeta, SyncClient, TokenMeta};
use rcontact_core::Vault;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use zeroize::Zeroizing;

use crate::vaults;
use crate::{
    after_password_unlock, app_data, check_new_password, finish_unlock, friendly, new_vault_path,
    remember_open, session_info, update_registry, vault_dir, AppState, CmdResult, VaultInfo,
};

const CREATOR_FILE: &str = "creator-token.json";

#[derive(Serialize, Deserialize, Default)]
struct CreatorStore {
    server_url: String,
    token: String,
}

#[derive(Serialize)]
pub struct CreatorConfigView {
    pub server_url: String,
    pub has_token: bool,
}

#[derive(Serialize)]
pub struct SharingView {
    pub tokens: Vec<TokenMeta>,
    pub invites: Vec<InviteMeta>,
}

#[derive(Serialize)]
pub struct MintedInviteView {
    pub invite_id: String,
    pub code: String,
    pub label: String,
    pub expires_at: i64,
}

fn creator_path(app: &AppHandle) -> CmdResult<PathBuf> {
    Ok(app_data(app)?.join(CREATOR_FILE))
}

fn load_creator(app: &AppHandle) -> CmdResult<CreatorStore> {
    let path = creator_path(app)?;
    Ok(std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default())
}

fn save_creator(app: &AppHandle, store: &CreatorStore) -> CmdResult<()> {
    let path = creator_path(app)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec(store).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn mark_member(app: &AppHandle, path: &Path, member: bool) {
    let key = vaults::key(path);
    let _ = update_registry(app, |r, _| vaults::set_member(r, &key, member));
}

fn owner_client_for_vault(v: &Vault) -> CmdResult<(String, SyncClient)> {
    if v.sync_role().map_err(friendly)?.is_member() {
        return Err("Only the vault owner can manage sharing.".into());
    }
    let cfg = v
        .sync_config()
        .map_err(friendly)?
        .ok_or("Sync is not set up for this vault yet.")?;
    let client = SyncClient::from_config(&cfg).map_err(friendly)?;
    Ok((v.vault_id().to_string(), client))
}

/// Sharing talks to the open vault, or to an unlocked linked vault when `vault_id` is set.
async fn owner_client(
    state: &AppState,
    vault_id: Option<String>,
) -> CmdResult<(String, SyncClient)> {
    let wanted = vault_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let g = state.vault.lock().await;
    let main = g.as_ref().ok_or("Vault is locked")?;
    let main_id = main.vault_id().to_string();
    if wanted.as_deref().map(|id| id == main_id).unwrap_or(true) {
        return owner_client_for_vault(main);
    }
    drop(g);
    let id = wanted.unwrap();
    let linked = state.linked.lock().unwrap();
    let v = linked
        .get(&id)
        .ok_or("That linked vault is not unlocked on this device.")?;
    owner_client_for_vault(v)
}

#[tauri::command]
pub async fn get_creator_config(app: AppHandle) -> CmdResult<CreatorConfigView> {
    let store = load_creator(&app)?;
    Ok(CreatorConfigView {
        server_url: store.server_url,
        has_token: !store.token.is_empty(),
    })
}

#[tauri::command]
pub async fn set_creator_config(
    app: AppHandle,
    server_url: String,
    token: String,
) -> CmdResult<CreatorConfigView> {
    let mut store = load_creator(&app)?;
    let url = server_url.trim().trim_end_matches('/').to_string();
    if !url.is_empty() {
        sync::validate_server_url(&url).map_err(friendly)?;
        store.server_url = url;
    }
    let token = token.trim();
    if !token.is_empty() {
        store.token = sync::sanitize_sync_token(token).map_err(friendly)?;
    }
    save_creator(&app, &store)?;
    Ok(CreatorConfigView {
        server_url: store.server_url,
        has_token: !store.token.is_empty(),
    })
}

#[tauri::command]
pub async fn clear_creator_token(app: AppHandle) -> CmdResult<CreatorConfigView> {
    let mut store = load_creator(&app)?;
    store.token.clear();
    save_creator(&app, &store)?;
    Ok(CreatorConfigView {
        server_url: store.server_url,
        has_token: false,
    })
}

/// Create a new local vault, provision it on the server with the saved creator
/// token, and open it as the owner.
#[tauri::command]
pub async fn create_shared_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    password: String,
    label: Option<String>,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    check_new_password(&password)?;
    let store = load_creator(&app)?;
    if store.token.is_empty() {
        return Err("Save a creator token in Settings → Shared first.".into());
    }
    if store.server_url.is_empty() {
        return Err("Save the sync server address with the creator token first.".into());
    }
    let dir = vault_dir(&app)?;
    let path = new_vault_path(&dir, &name);
    state.lock_all().await;
    let label = label.filter(|s| !s.trim().is_empty());
    match sync::provision_shared_vault(
        &path,
        name.trim(),
        &password,
        &store.server_url,
        &store.token,
        label.as_deref(),
    )
    .await
    {
        Ok((v, _, _)) => {
            mark_member(&app, &path, false);
            state.set_vault(v).await;
            after_password_unlock(&app, &state).await;
            let i = finish_unlock(&app, &state).await?;
            remember_open(&app, &i);
            Ok(i)
        }
        Err(e) => {
            let _ = Vault::delete_closed_vault_file(&path);
            Err(friendly(e))
        }
    }
}

/// Redeem a `rvault-join:v1:…` invite, store the vault in private storage as a
/// member, and optionally link it into the open vault.
#[tauri::command]
pub async fn join_shared_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    join_code: String,
    password: String,
    name: String,
    link_into_open: bool,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    let dir = vault_dir(&app)?;
    let display = if name.trim().is_empty() {
        "Shared vault"
    } else {
        name.trim()
    };
    let path = new_vault_path(&dir, display);
    let url = if server_url.trim().is_empty() {
        load_creator(&app)?.server_url
    } else {
        server_url.trim().trim_end_matches('/').to_string()
    };
    if url.is_empty() {
        return Err("Please enter the sync server address.".into());
    }

    let open_before = state.vault.lock().await.is_some();
    match sync::join_shared_vault(&path, &url, &join_code, &password, Some(display)).await {
        Ok((v, _, _)) => {
            mark_member(&app, &path, true);
            if link_into_open && open_before {
                drop(v);
                let files = crate::linked_session::vault_files(&app)?;
                {
                    let mut g = state.vault.lock().await;
                    let main = g.as_mut().ok_or("Vault is locked")?;
                    rcontact_core::links::link_vault(main, &path, &password, &files)
                        .map_err(friendly)?;
                }
                crate::linked_session::unlock_linked_for_open_vault(&app, &state).await?;
                crate::live_sync::restart(&app).await;
                session_info(&state).await
            } else {
                state.lock_all().await;
                state.set_vault(v).await;
                after_password_unlock(&app, &state).await;
                let i = finish_unlock(&app, &state).await?;
                remember_open(&app, &i);
                Ok(i)
            }
        }
        Err(e) => {
            let _ = Vault::delete_closed_vault_file(&path);
            Err(friendly(e))
        }
    }
}

#[tauri::command]
pub async fn list_sharing(
    state: State<'_, AppState>,
    vault_id: Option<String>,
) -> CmdResult<SharingView> {
    sharing_view(&state, vault_id).await
}

async fn sharing_view(state: &AppState, vault_id: Option<String>) -> CmdResult<SharingView> {
    let (id, client) = owner_client(state, vault_id).await?;
    let tokens = client.list_tokens(&id).await.map_err(friendly)?;
    let invites = client.list_invites(&id).await.map_err(friendly)?;
    Ok(SharingView {
        tokens: tokens.tokens,
        invites: invites.invites,
    })
}

#[tauri::command]
pub async fn mint_member_invite(
    state: State<'_, AppState>,
    label: Option<String>,
    vault_id: Option<String>,
) -> CmdResult<MintedInviteView> {
    let (id, client) = owner_client(&state, vault_id).await?;
    let created = client
        .create_invite(
            &id,
            &CreateInviteRequest {
                label: label.filter(|s| !s.trim().is_empty()),
                expires_in_secs: None,
            },
        )
        .await
        .map_err(friendly)?;
    Ok(MintedInviteView {
        invite_id: created.invite_id,
        code: created.code,
        label: created.label,
        expires_at: created.expires_at,
    })
}

#[tauri::command]
pub async fn revoke_member_invite(
    state: State<'_, AppState>,
    invite_id: String,
    vault_id: Option<String>,
) -> CmdResult<SharingView> {
    let (id, client) = owner_client(&state, vault_id.clone()).await?;
    client
        .revoke_invite(&id, invite_id.trim())
        .await
        .map_err(friendly)?;
    sharing_view(&state, vault_id).await
}

#[tauri::command]
pub async fn revoke_member_token(
    state: State<'_, AppState>,
    token_id: String,
    vault_id: Option<String>,
) -> CmdResult<SharingView> {
    let (id, client) = owner_client(&state, vault_id.clone()).await?;
    client
        .revoke_token(&id, token_id.trim())
        .await
        .map_err(friendly)?;
    sharing_view(&state, vault_id).await
}

/// Owner wipe: delete the vault on the server for every client, then remove
/// the local copy on this device.
#[tauri::command]
pub async fn wipe_shared_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: Option<String>,
) -> CmdResult<()> {
    let (id, client) = owner_client(&state, vault_id).await?;
    client.wipe_vault(&id).await.map_err(friendly)?;
    crate::remote_wipe::wipe_vault_access(&app, &id, "vault_wiped").await;
    Ok(())
}

/// Bulk export of the open vault (and owner-role linked vaults). Member vaults
/// are refused; contacts that live in a linked member vault are left out.
#[tauri::command]
pub async fn export_contacts_file(
    state: State<'_, AppState>,
    dest_path: String,
    format: String,
) -> CmdResult<()> {
    let dest = crate::mobile_files::dialog_fs_path(&dest_path)?;
    if dest.as_os_str().is_empty() {
        return Err("Please choose where to save the export.".into());
    }
    write_contacts_export(&state, &dest, &format).await
}

/// Write a JSON / CSV / vCard export of the open vault to `dest`.
pub async fn write_contacts_export(
    state: &State<'_, AppState>,
    dest: &std::path::Path,
    format: &str,
) -> CmdResult<()> {
    let format = ExportFormat::parse(format).map_err(friendly)?;
    let body = {
        let g = state.vault.lock().await;
        let main = g.as_ref().ok_or("Vault is locked")?;
        let linked = state.linked.lock().unwrap();
        export_contacts(main, &linked, format).map_err(friendly)?
    };
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the destination folder: {e}"))?;
        }
    }
    std::fs::write(dest, body).map_err(|e| format!("Could not write the export: {e}"))?;
    Ok(())
}

/// After unlock, persist the member flag so the vault list can hide paths.
pub fn remember_role(app: &AppHandle, info: &VaultInfo) {
    mark_member(app, Path::new(&info.path), info.sync_role == "member");
}
