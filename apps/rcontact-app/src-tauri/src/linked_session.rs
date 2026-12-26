//! Session helpers for linked shared vaults.
//!
//! Unlocking the main vault unwraps each linked vault's stored key and opens
//! the file when it is present. Contact commands route to the vault that owns
//! the record. Locking the main vault drops every linked vault too.

use std::collections::HashMap;
use std::path::PathBuf;

use rcontact_core::links::{self, LinkNotice, VaultFiles};
use rcontact_core::search::ContactSummary;
use rcontact_core::sync::{self, SyncClient, SyncReport};
use rcontact_core::{Contact, Vault};
use tauri::AppHandle;

use crate::vaults;
use crate::{friendly, update_registry, AppState, CmdResult};

/// Vault id → path for every vault file known on this device (including hidden).
pub fn vault_files(app: &AppHandle) -> CmdResult<VaultFiles> {
    let list = update_registry(app, |r, dir| vaults::list(r, dir, true))?;
    let mut files = HashMap::new();
    for v in list {
        let path = PathBuf::from(&v.path);
        let id = v
            .vault_id
            .clone()
            .or_else(|| Vault::peek_vault_id(&path).ok());
        if let Some(id) = id {
            files.insert(id, path);
        }
    }
    Ok(files)
}

/// Open linked vaults for the currently unlocked main vault. Failures become
/// notices; the main vault stays open.
pub async fn unlock_linked_for_open_vault(app: &AppHandle, state: &AppState) -> CmdResult<()> {
    let files = vault_files(app)?;
    let (opened, notices) = {
        let guard = state.vault.lock().await;
        let Some(main) = guard.as_ref() else {
            return Ok(());
        };
        links::unlock_linked(main, &files)
    };
    *state.linked.lock().unwrap() = opened;
    *state.link_notices.lock().unwrap() = notices;
    // Cache data keys so Move… into a linked vault does not ask again.
    let exported: Vec<(String, _)> = {
        let linked = state.linked.lock().unwrap();
        linked
            .iter()
            .map(|(id, v)| (id.clone(), v.export_data_key()))
            .collect()
    };
    {
        let mut keys = state.share_keys.lock().await;
        for (id, key) in exported {
            keys.insert(id, key);
        }
    }
    Ok(())
}

/// Combined vault info extras for the UI.
#[derive(Clone, serde::Serialize)]
pub struct LinkedVaultView {
    pub vault_id: String,
    pub name: String,
    pub unlocked: bool,
    /// `owner` or `member` when the linked vault is unlocked.
    #[serde(default)]
    pub sync_role: String,
    /// True when the unlocked linked vault has its own sync settings.
    #[serde(default)]
    pub has_sync: bool,
    /// Sync server address (never the token). Empty when unknown or not synced.
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub has_token: bool,
    /// Active contacts, when the linked vault is unlocked.
    #[serde(default)]
    pub contact_count: usize,
}

pub async fn linked_views(state: &AppState) -> Vec<LinkedVaultView> {
    let main = state.vault.lock().await;
    let Some(main) = main.as_ref() else {
        return Vec::new();
    };
    let linked = state.linked.lock().unwrap();
    main.links()
        .into_iter()
        .map(|l| {
            let opened = linked.get(&l.target_vault_id);
            let sync = opened.and_then(|v| v.sync_config().ok().flatten());
            LinkedVaultView {
                unlocked: opened.is_some(),
                name: opened
                    .map(|v| v.meta().name.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or(l.display_name),
                sync_role: opened
                    .and_then(|v| v.sync_role().ok())
                    .map(|r| r.as_str().to_string())
                    .unwrap_or_else(|| "owner".into()),
                has_sync: sync.as_ref().is_some_and(|c| !c.token.is_empty()),
                server_url: sync
                    .as_ref()
                    .map(|c| c.server_url.clone())
                    .unwrap_or_default(),
                has_token: sync.as_ref().is_some_and(|c| !c.token.is_empty()),
                contact_count: opened.map(|v| v.contact_count()).unwrap_or(0),
                vault_id: l.target_vault_id,
            }
        })
        .collect()
}

pub async fn notices(state: &AppState) -> Vec<LinkNotice> {
    state.link_notices.lock().unwrap().clone()
}

pub async fn combined_list(
    state: &AppState,
    query: &str,
    letter: Option<&str>,
) -> CmdResult<Vec<ContactSummary>> {
    let main = state.vault.lock().await;
    let main = main.as_ref().ok_or("Vault is locked")?;
    let linked = state.linked.lock().unwrap();
    Ok(links::combined_search(main, &linked, query, letter))
}

pub async fn combined_trashed(state: &AppState) -> CmdResult<Vec<ContactSummary>> {
    let main = state.vault.lock().await;
    let main = main.as_ref().ok_or("Vault is locked")?;
    let linked = state.linked.lock().unwrap();
    links::combined_trashed(main, &linked).map_err(friendly)
}

/// Resolve which vault owns a contact. Empty `contact_id` means a new contact
/// (defaults to the main vault unless `vault_id` names an unlocked linked vault).
pub async fn resolve_owner(
    state: &AppState,
    vault_id: Option<&str>,
    contact_id: &str,
) -> CmdResult<String> {
    let main = state.vault.lock().await;
    let main = main.as_ref().ok_or("Vault is locked")?;
    let linked = state.linked.lock().unwrap();
    links::resolve_vault_id(main, &linked, vault_id, contact_id).map_err(friendly)
}

pub fn stamp(mut c: Contact, vault_id: &str) -> Contact {
    c.vault_id = vault_id.to_string();
    c
}

/// Sync the main vault (if configured) and every unlocked linked vault that
/// has its own sync settings. Linked-vault failures are collected; a main
/// vault sync error is returned.
pub async fn sync_main_and_linked(state: &AppState, require_main: bool) -> CmdResult<SyncReport> {
    let mut report = SyncReport::default();
    {
        let mut guard = state.vault.lock().await;
        let v = guard.as_mut().ok_or("Vault is locked")?;
        match v.sync_config().map_err(friendly)? {
            Some(cfg) => {
                let client = SyncClient::from_config(&cfg).map_err(friendly)?;
                let vault_id = v.vault_id().to_string();
                report = sync::sync_vault(v, &client).await.map_err(|e| {
                    if e.is_access_lost() {
                        crate::remote_wipe::access_lost_tag(&vault_id, &e)
                    } else {
                        friendly(e)
                    }
                })?;
            }
            None if require_main => {
                // Linked vaults may still sync below.
            }
            None => {}
        }
    }
    let ids: Vec<String> = state.linked.lock().unwrap().keys().cloned().collect();
    let mut linked_synced = false;
    for id in ids {
        let mut vault = {
            let mut linked = state.linked.lock().unwrap();
            linked.remove(&id)
        };
        let Some(mut v) = vault.take() else {
            continue;
        };
        let synced = match v.sync_config() {
            Ok(Some(cfg)) => match SyncClient::from_config(&cfg) {
                Ok(client) => match sync::sync_vault(&mut v, &client).await {
                    Ok(r) => Some(r),
                    Err(e) if e.is_access_lost() => {
                        let tag = crate::remote_wipe::access_lost_tag(&id, &e);
                        state.linked.lock().unwrap().insert(id, v);
                        return Err(tag);
                    }
                    Err(_) => None,
                },
                Err(_) => None,
            },
            _ => None,
        };
        if let Some(r) = synced {
            linked_synced = true;
            report.pulled += r.pulled;
            report.pushed += r.pushed;
            report.applied += r.applied;
            report.merged += r.merged;
            report.conflicts += r.conflicts;
            report.conflict_copies += r.conflict_copies;
            report.rejected += r.rejected;
            report.retries += r.retries;
            report.latest_seq = report.latest_seq.max(r.latest_seq);
        }
        state.linked.lock().unwrap().insert(id, v);
    }
    if require_main {
        let main_has_sync = state
            .vault
            .lock()
            .await
            .as_ref()
            .and_then(|v| v.sync_config().ok().flatten())
            .is_some();
        if !main_has_sync && !linked_synced {
            return Err("Sync is not set up for this vault yet".into());
        }
    }
    // After the main vault syncs, link records may have arrived from another
    // device: reopen linked vaults.
    Ok(report)
}

/// Refresh unlocked linked vaults after a sync that may have changed link records.
pub async fn refresh_linked_after_sync(app: &AppHandle, state: &AppState) -> CmdResult<()> {
    unlock_linked_for_open_vault(app, state).await
}

pub async fn any_sync_configured(state: &AppState) -> bool {
    if state
        .vault
        .lock()
        .await
        .as_ref()
        .and_then(|v| v.sync_config().ok().flatten())
        .is_some()
    {
        return true;
    }
    state
        .linked
        .lock()
        .unwrap()
        .values()
        .any(|v| v.sync_config().ok().flatten().is_some())
}
