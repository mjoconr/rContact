//! Tauri 2 backend: exposes the encrypted vault to the React UI.
//!
//! Only the currently unlocked vault is held in memory (behind a mutex);
//! locking drops it, which zeroizes the vault key.

mod live_sync;
mod pairing;
mod quick_unlock;
mod updater;

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};

#[cfg(desktop)]
use rcontact_core::crypto::KdfParams;
use rcontact_core::pairing::PairingPayload;
use rcontact_core::scanner::{CredentialSuggestion, NoteScan};
use rcontact_core::search::ContactSummary;
use rcontact_core::sync::{self, SyncClient, SyncReport};
use rcontact_core::vault::SyncConfig;
use std::collections::HashMap;

use rcontact_core::password::PasswordOptions;
use rcontact_core::totp::{self, TotpCode};
use rcontact_core::{password, Contact, Vault};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

/// Idle time after which the **Rust side** locks the vault on its own. The UI
/// locks after 10 minutes without input; this is a backstop one minute later
/// so a frozen, hidden or compromised web view can't keep the vault open.
const BACKEND_AUTO_LOCK: Duration = Duration::from_secs(11 * 60);
/// How often the backend checks for idleness.
const AUTO_LOCK_TICK: Duration = Duration::from_secs(15);
/// Minimum length for a *new* master password (create / import / change).
const MIN_NEW_PASSWORD_CHARS: usize = 8;

struct AppState {
    vault: Mutex<Option<Vault>>,
    /// Data keys of *other* vaults unlocked during this session for "Share…",
    /// keyed by vault id. Zeroized and cleared whenever the main vault locks.
    share_keys: Mutex<HashMap<String, Zeroizing<Vec<u8>>>>,
    /// Last user activity (any vault command or a UI heartbeat).
    last_activity: StdMutex<Instant>,
    /// The secret most recently put on the clipboard by `copy_secret`, so it
    /// can be wiped on lock (only if the clipboard still holds it).
    clipboard_secret: StdMutex<Option<Zeroizing<String>>>,
    /// Live (SSE) sync watcher + the "a sync is running" counter.
    live: live_sync::LiveSync,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            vault: Mutex::new(None),
            share_keys: Mutex::new(HashMap::new()),
            last_activity: StdMutex::new(Instant::now()),
            clipboard_secret: StdMutex::new(None),
            live: live_sync::LiveSync::default(),
        }
    }
}

impl AppState {
    async fn set_vault(&self, v: Vault) {
        self.live.stop(); // never keep watching the vault being replaced
        self.share_keys.lock().await.clear();
        *self.vault.lock().await = Some(v);
        self.touch();
    }

    async fn lock_all(&self) {
        // Stop the live-sync watcher first so it can never outlive the vault
        // (and can't make the lock wait for a network round trip).
        self.live.stop();
        *self.vault.lock().await = None;
        self.share_keys.lock().await.clear();
    }

    /// Record user activity (resets the backend auto-lock timer).
    fn touch(&self) {
        if let Ok(mut t) = self.last_activity.lock() {
            *t = Instant::now();
        }
    }

    fn idle_for(&self) -> Duration {
        self.last_activity
            .lock()
            .map(|t| t.elapsed())
            .unwrap_or(Duration::MAX)
    }

    fn remember_clipboard_secret(&self, text: &str) {
        if let Ok(mut c) = self.clipboard_secret.lock() {
            *c = Some(Zeroizing::new(text.to_string()));
        }
    }

    fn take_clipboard_secret(&self) -> Option<Zeroizing<String>> {
        self.clipboard_secret.lock().ok().and_then(|mut c| c.take())
    }
}

/// `true` once the vault has been idle for at least `limit`.
fn idle_expired(idle: Duration, limit: Duration) -> bool {
    idle >= limit
}

/// Clear the clipboard only if it still holds `secret` (never clobber
/// something the user copied from another app in the meantime).
fn clear_clipboard_if_unchanged(app: &AppHandle, secret: &str) {
    if let Ok(current) = app.clipboard().read_text() {
        let current = Zeroizing::new(current);
        if current.as_str() == secret {
            let _ = app.clipboard().write_text(String::new());
        }
    }
}

/// Lock everything and wipe a copied secret still sitting on the clipboard.
async fn lock_and_wipe(app: &AppHandle, state: &AppState) {
    state.lock_all().await;
    if let Some(secret) = state.take_clipboard_secret() {
        clear_clipboard_if_unchanged(app, &secret);
    }
}

/// Background task: lock the vault after [`BACKEND_AUTO_LOCK`] without
/// activity and tell the UI (`vault-locked` event) so it shows the lock screen.
fn spawn_auto_lock(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(AUTO_LOCK_TICK).await;
            let state = app.state::<AppState>();
            if !idle_expired(state.idle_for(), BACKEND_AUTO_LOCK) {
                continue;
            }
            let was_open = state.vault.lock().await.is_some();
            if was_open {
                lock_and_wipe(&app, &state).await;
                let _ = app.emit("vault-locked", "idle");
            }
        }
    });
}

fn check_new_password(pw: &str) -> CmdResult<()> {
    if pw.chars().count() < MIN_NEW_PASSWORD_CHARS {
        return Err("Please use at least 8 characters.".into());
    }
    Ok(())
}

type CmdResult<T> = Result<T, String>;

fn friendly(e: rcontact_core::Error) -> String {
    match e {
        rcontact_core::Error::WrongPassword => "Wrong password — please try again.".into(),
        other => other.to_string(),
    }
}

#[derive(Serialize)]
struct VaultFile {
    path: String,
    file_name: String,
    label: String,
}

#[derive(Serialize)]
struct VaultInfo {
    path: String,
    vault_id: String,
    name: String,
    custom_labels: Vec<String>,
    contact_count: usize,
    /// Contacts in Recently Deleted.
    trash_count: usize,
    has_sync: bool,
}

#[derive(Serialize)]
struct SyncConfigView {
    server_url: String,
    has_token: bool,
}

#[cfg(desktop)]
#[derive(Serialize)]
struct ImportOutcome {
    stats: rcontact_import::ImportStats,
    vault: VaultInfo,
}

fn info(v: &Vault) -> VaultInfo {
    VaultInfo {
        path: v.path().display().to_string(),
        vault_id: v.vault_id().to_string(),
        name: v.meta().name.clone(),
        custom_labels: v.meta().custom_labels.clone(),
        contact_count: v.contact_count(),
        trash_count: v.trash_count(),
        has_sync: v.sync_config().ok().flatten().is_some(),
    }
}

/// Permanently remove contacts that have sat in Recently Deleted for longer
/// than the retention period. Runs right after a vault is unlocked; a failure
/// here must never stop the vault from opening.
fn purge_expired_trash(v: &mut Vault) {
    let _ = v.purge_expired_trash(rcontact_core::vault::TRASH_RETENTION_DAYS);
}

fn vault_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("vaults");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// File name for a new vault: safe characters only, never overwrites.
fn new_vault_path(dir: &Path, name: &str) -> PathBuf {
    let mut stem: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    stem = stem.trim_matches('_').to_string();
    if stem.is_empty() {
        stem = "vault".into();
    }
    let mut p = dir.join(format!("{stem}.vault"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem}-{n}.vault"));
        n += 1;
    }
    p
}

/// Only allow opening vault files that live in our vault directory.
fn checked_vault_path(app: &AppHandle, path: &str) -> CmdResult<PathBuf> {
    let dir = vault_dir(app)?.canonicalize().map_err(|e| e.to_string())?;
    let p = Path::new(path)
        .canonicalize()
        .map_err(|_| "Vault file not found".to_string())?;
    if p.parent() != Some(dir.as_path()) || p.extension().and_then(|e| e.to_str()) != Some("vault")
    {
        return Err("That file is not in the rContact vault folder".into());
    }
    Ok(p)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ vault commands

#[tauri::command]
async fn list_vaults(app: AppHandle) -> CmdResult<Vec<VaultFile>> {
    let dir = vault_dir(&app)?;
    let mut out: Vec<VaultFile> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("vault"))
        .map(|p| {
            let file_name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let label = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .replace('_', " ");
            VaultFile {
                path: p.display().to_string(),
                file_name,
                label,
            }
        })
        .collect();
    out.sort_by_key(|a| a.label.to_lowercase());
    Ok(out)
}

#[tauri::command]
async fn create_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    password: String,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    check_new_password(&password)?;
    let path = new_vault_path(&vault_dir(&app)?, &name);
    let v = blocking(move || Vault::create(&path, &name, &password))
        .await?
        .map_err(friendly)?;
    let i = info(&v);
    state.set_vault(v).await;
    Ok(i)
}

#[tauri::command]
async fn open_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    password: String,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    let p = checked_vault_path(&app, &path)?;
    state.lock_all().await; // lock whatever was open
    let v = blocking(move || {
        let mut v = Vault::open(&p, &password)?;
        purge_expired_trash(&mut v);
        Ok::<_, rcontact_core::Error>(v)
    })
    .await?
    .map_err(friendly)?;
    let i = info(&v);
    state.set_vault(v).await;
    live_sync::restart(&app).await;
    Ok(i)
}

#[tauri::command]
async fn lock_vault(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    lock_and_wipe(&app, &state).await;
    Ok(())
}

/// UI heartbeat on keyboard / mouse / touch activity (throttled in the UI) so
/// the backend auto-lock doesn't fire while someone is reading a contact.
#[tauri::command]
fn touch_activity(state: State<'_, AppState>) {
    state.touch();
}

#[tauri::command]
async fn vault_info(state: State<'_, AppState>) -> CmdResult<Option<VaultInfo>> {
    Ok(state.vault.lock().await.as_ref().map(info))
}

#[tauri::command]
async fn change_password(
    app: AppHandle,
    state: State<'_, AppState>,
    old_password: String,
    new_password: String,
) -> CmdResult<()> {
    let (old, new) = (Zeroizing::new(old_password), Zeroizing::new(new_password));
    check_new_password(&new)?;
    let mut g = state.vault.lock().await;
    let v = g.as_mut().ok_or("Vault is locked")?;
    v.change_password(&old, &new).map_err(friendly)?;
    // A new master password turns off every shortcut that skipped the old one
    // on this device (Quick Unlock / Face ID key and app PIN).
    quick_unlock::clear_all(&app_data(&app)?, v.vault_id())
}

/// Check that `path` is a `.vault` file directly inside the app's vault folder.
/// Both the folder and the file's parent directory are canonicalized, so `..`
/// segments or symlinks can't point the deletion at anything else.
fn vault_path_in_dir(dir: &Path, path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) != Some("vault") {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    match (dir.canonicalize(), parent.canonicalize()) {
        (Ok(d), Ok(p)) => p == d,
        _ => false,
    }
}

/// User-facing message for a failed master-password check before deletion.
const INCORRECT_MASTER_PASSWORD: &str = "Incorrect master password.";

/// Verify the open vault's master password (step 2 of "Delete Vault from This
/// Device"). Changes nothing. `delete_vault` verifies again on the final click.
#[tauri::command]
async fn verify_vault_password(state: State<'_, AppState>, password: String) -> CmdResult<()> {
    let password = Zeroizing::new(password);
    let g = state.vault.lock().await;
    let v = g.as_ref().ok_or("Vault is locked")?;
    v.verify_password(&password)
        .map_err(|_| INCORRECT_MASTER_PASSWORD.to_string())
}

/// Permanently delete the open vault **from this device only** (the sync
/// server and other devices are not contacted). Guarded by the master
/// password, which is checked again here even if the UI already verified it.
///
/// Order: verify password → check the path is inside the vault folder → stop
/// live sync → clear Quick Unlock / Face ID / Touch ID key, app PIN and PIN
/// attempt counter → forget cached share keys → close SQLite → delete the
/// `.vault` file and its `-wal` / `-shm` side files.
#[tauri::command]
async fn delete_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    password: String,
) -> CmdResult<()> {
    let password = Zeroizing::new(password);
    let dir = vault_dir(&app)?;
    // Hold the vault lock for the whole operation so no sync or command can
    // touch the vault while it is being removed.
    let mut g = state.vault.lock().await;
    let v = g.as_ref().ok_or("Vault is locked")?;
    v.verify_password(&password)
        .map_err(|_| INCORRECT_MASTER_PASSWORD.to_string())?;
    let v = g.as_ref().ok_or("Vault is locked")?;
    let vault_path = v.path().to_path_buf();
    let vault_id = v.vault_id().to_string();
    if !vault_path_in_dir(&dir, &vault_path) {
        return Err("That file is not in the rContact vault folder, so it was not deleted.".into());
    }

    // Nothing has changed up to here.
    state.live.stop();
    if let Err(e) = quick_unlock::clear_all(&app_data(&app)?, &vault_id) {
        // Fail soft: a missing keychain item is already treated as success by
        // clear_all; anything else must not block deleting the vault.
        eprintln!("delete_vault: could not clear Quick Unlock data: {e}");
    }
    {
        let mut keys = state.share_keys.lock().await;
        keys.remove(&vault_id);
        keys.clear();
    }
    // Drop the handle so SQLite closes the file before it is deleted.
    drop(g.take());
    blocking(move || Vault::delete_closed_vault_file(&vault_path))
        .await?
        .map_err(|e| format!("The vault was closed, but its file could not be deleted: {e}"))?;
    Ok(())
}

// ------------------------------------------------------------------ contacts

macro_rules! with_vault {
    ($state:expr, $v:ident => $body:expr) => {{
        $state.touch();
        let mut guard = $state.vault.lock().await;
        let $v = guard
            .as_mut()
            .ok_or_else(|| "Vault is locked".to_string())?;
        $body
    }};
}

#[tauri::command]
async fn list_contacts(
    state: State<'_, AppState>,
    query: String,
    letter: Option<String>,
) -> CmdResult<Vec<ContactSummary>> {
    with_vault!(state, v => Ok(v.search(&query, letter.as_deref())))
}

#[tauri::command]
async fn get_contact(state: State<'_, AppState>, id: String) -> CmdResult<Contact> {
    with_vault!(state, v => v.get_contact(&id).cloned().ok_or_else(|| "Contact not found".to_string()))
}

#[tauri::command]
async fn save_contact(state: State<'_, AppState>, contact: Contact) -> CmdResult<Contact> {
    with_vault!(state, v => v.upsert_contact(contact).map_err(friendly))
}

/// The Delete button: moves the contact to Recently Deleted (restorable for
/// 30 days). Nothing is permanently removed by this command.
#[tauri::command]
async fn trash_contact(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    with_vault!(state, v => v.trash_contact(&id).map_err(friendly))
}

#[tauri::command]
async fn restore_contact(state: State<'_, AppState>, id: String) -> CmdResult<Contact> {
    with_vault!(state, v => v.restore_contact(&id).map_err(friendly))
}

#[tauri::command]
async fn list_trashed(state: State<'_, AppState>) -> CmdResult<Vec<ContactSummary>> {
    with_vault!(state, v => v.list_trashed().map_err(friendly))
}

/// Permanently delete one contact that is in Recently Deleted.
#[tauri::command]
async fn purge_contact(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    with_vault!(state, v => v.purge_contact(&id).map_err(friendly))
}

/// Permanently delete everything in Recently Deleted; returns how many.
#[tauri::command]
async fn empty_trash(state: State<'_, AppState>) -> CmdResult<usize> {
    with_vault!(state, v => v.empty_trash().map_err(friendly))
}

#[tauri::command]
async fn scan_notes(state: State<'_, AppState>, id: String) -> CmdResult<NoteScan> {
    with_vault!(state, v => v.scan_notes(&id).map_err(friendly))
}

#[tauri::command]
async fn extract_credential(
    state: State<'_, AppState>,
    id: String,
    suggestion: CredentialSuggestion,
) -> CmdResult<Contact> {
    with_vault!(state, v => v.extract_credential(&id, &suggestion).map_err(friendly))
}

#[tauri::command]
fn generate_password(length: usize, symbols: bool) -> String {
    password::generate_password(length, symbols)
}

/// Password / passphrase with the "⚙ Options" rules.
#[tauri::command]
fn generate_password_with(options: PasswordOptions) -> String {
    password::generate(&options)
}

/// Current 2FA code for a Base32 secret or `otpauth://` URI.
#[tauri::command]
fn totp_code(secret: String) -> CmdResult<TotpCode> {
    let secret = Zeroizing::new(secret);
    totp::totp_now(&secret).map_err(|e| match e {
        rcontact_core::Error::Invalid(m) => m,
        other => other.to_string(),
    })
}

// ------------------------------------------------------------------ sharing

/// Result of moving/copying a contact to another vault.
#[derive(Serialize)]
struct TransferView {
    /// The source contact (with its updated share links) when a copy was kept.
    source: Option<Contact>,
    target_vault_name: String,
    /// `false` = a copy was kept in this vault.
    moved: bool,
    source_removed: bool,
}

#[derive(Serialize)]
struct ShareTarget {
    vault_id: String,
    path: String,
    label: String,
    /// True when the target's password is needed (not unlocked this session).
    needs_password: bool,
}

/// Other vaults this contact can be shared into.
#[tauri::command]
async fn share_targets(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Vec<ShareTarget>> {
    let current = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string())
        .ok_or("Vault is locked")?;
    let keys = state.share_keys.lock().await;
    let mut out = Vec::new();
    for f in list_vaults(app).await? {
        let Ok(id) = Vault::peek_vault_id(&f.path) else {
            continue;
        };
        if id == current {
            continue;
        }
        out.push(ShareTarget {
            needs_password: !keys.contains_key(&id),
            vault_id: id,
            path: f.path,
            label: f.label,
        });
    }
    Ok(out)
}

/// Share (or update the shared copy of) contact `id` into another vault. The
/// copy is re-encrypted under the target vault's own key. Notes and Logins
/// are only copied when explicitly requested.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn share_contact(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    target_path: String,
    target_password: Option<String>,
    include_notes: bool,
    include_logins: bool,
    keep_copy: bool,
) -> CmdResult<TransferView> {
    let p = checked_vault_path(&app, &target_path)?;
    let target_id = Vault::peek_vault_id(&p).map_err(friendly)?;
    let target_password = target_password.map(Zeroizing::new);
    let cached = state.share_keys.lock().await.get(&target_id).cloned();
    let mut target = blocking(move || -> CmdResult<Vault> {
        match (target_password.as_ref().filter(|p| !p.is_empty()), cached) {
            (Some(pw), _) => Vault::open(&p, pw).map_err(friendly),
            (None, Some(key)) => Vault::open_with_key(&p, &key).map_err(friendly),
            (None, None) => Err("Please enter the other vault's master password.".into()),
        }
    })
    .await??;
    state
        .share_keys
        .lock()
        .await
        .insert(target_id, target.export_data_key());
    with_vault!(state, v => {
        let out = v
            .transfer_contact_to(&id, &mut target, include_notes, include_logins, keep_copy)
            .map_err(friendly)?;
        Ok(TransferView {
            source: out.source,
            target_vault_name: out.target_vault_name,
            moved: !keep_copy,
            source_removed: out.source_removed,
        })
    })
}

// ------------------------------------------------------------------ backup

/// Save a consistent, still-encrypted copy of the open vault to `dest_path`
/// (chosen by the user in a save dialog).
#[cfg(desktop)]
#[tauri::command]
async fn export_vault_backup(state: State<'_, AppState>, dest_path: String) -> CmdResult<()> {
    let dest = PathBuf::from(dest_path.trim());
    if dest.as_os_str().is_empty() {
        return Err("Please choose where to save the backup.".into());
    }
    with_vault!(state, v => v.backup_to(&dest).map_err(|e| match e {
        rcontact_core::Error::AlreadyExists(_) => "A file with that name already exists — choose another name.".to_string(),
        other => friendly(other),
    }))
}

#[cfg(mobile)]
#[tauri::command]
async fn export_vault_backup(state: State<'_, AppState>, dest_path: String) -> CmdResult<()> {
    let _ = (state, dest_path);
    Err("Exporting an encrypted backup is desktop-only in this version.".into())
}

// ------------------------------------------------------------------ quick unlock

#[derive(Serialize)]
struct QuickUnlockStatus {
    /// This build/platform can use Quick Unlock.
    supported: bool,
    /// Device unlock (keychain / Face ID) turned on for this vault.
    enabled: bool,
    /// An app PIN is set for this vault on this device.
    pin_enabled: bool,
    /// What the device prompt is called on this device ("Face ID", "Touch ID",
    /// "Passcode", "Mac Password"), or None when no prompt is shown.
    biometric: Option<String>,
}

fn app_data(app: &AppHandle) -> CmdResult<PathBuf> {
    // vault_dir() creates <app data>/vaults; the marker lives beside it.
    Ok(vault_dir(app)?
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default())
}

/// Name of the system prompt that guards the stored key on this device.
#[cfg(mobile)]
fn device_auth_label(app: &AppHandle) -> Option<String> {
    use tauri_plugin_biometric::{BiometricExt, BiometryType};
    match app.biometric().status() {
        Ok(s) if s.is_available => Some(
            match s.biometry_type {
                BiometryType::FaceID => "Face ID",
                BiometryType::TouchID => "Touch ID",
                BiometryType::None => "Passcode",
            }
            .to_string(),
        ),
        // No biometry enrolled: the device passcode still works.
        _ => Some("Passcode".to_string()),
    }
}

/// macOS: `Touch ID` (or `Mac Password` when there is no finger scanner).
#[cfg(target_os = "macos")]
fn device_auth_label(_app: &AppHandle) -> Option<String> {
    quick_unlock::macos_biometric_label().map(str::to_string)
}

#[cfg(not(any(mobile, target_os = "macos")))]
fn device_auth_label(_app: &AppHandle) -> Option<String> {
    None
}

/// iPhone: show the Face ID prompt (falling back to the device passcode)
/// before the stored key is read. Enforced here in Rust, so the web view can't
/// skip it. Desktop: no prompt (the OS keychain is the gate).
#[cfg(mobile)]
async fn device_auth(app: &AppHandle, reason: &str) -> CmdResult<()> {
    use tauri_plugin_biometric::{AuthOptions, BiometricExt};
    let app = app.clone();
    let reason = reason.to_string();
    blocking(move || {
        app.biometric()
            .authenticate(
                reason,
                AuthOptions {
                    allow_device_credential: true,
                    cancel_title: Some("Cancel".into()),
                    ..Default::default()
                },
            )
            .map_err(|e| format!("Face ID / passcode check didn't complete ({e})."))
    })
    .await?
}

/// macOS: Touch ID (with "Use Password…" fallback to the Mac login password),
/// run on a worker thread so the main thread keeps pumping the sheet's events.
#[cfg(target_os = "macos")]
async fn device_auth(_app: &AppHandle, reason: &str) -> CmdResult<()> {
    let reason = reason.to_string();
    blocking(move || quick_unlock::macos_authenticate(&reason)).await?
}

#[cfg(not(any(mobile, target_os = "macos")))]
async fn device_auth(_app: &AppHandle, _reason: &str) -> CmdResult<()> {
    Ok(())
}

/// Quick Unlock status for a vault file (lock screen) or the open vault (path = None).
#[tauri::command]
async fn quick_unlock_status(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> CmdResult<QuickUnlockStatus> {
    let id = match path {
        Some(p) => Vault::peek_vault_id(checked_vault_path(&app, &p)?).map_err(friendly)?,
        None => state
            .vault
            .lock()
            .await
            .as_ref()
            .map(|v| v.vault_id().to_string())
            .ok_or("Vault is locked")?,
    };
    let dir = app_data(&app)?;
    let supported = quick_unlock::supported();
    let biometric = if supported {
        let a = app.clone();
        blocking(move || device_auth_label(&a)).await?
    } else {
        None
    };
    Ok(QuickUnlockStatus {
        supported,
        enabled: quick_unlock::enabled_ids(&dir).contains(&id),
        pin_enabled: quick_unlock::pin_enabled(&dir, &id),
        biometric,
    })
}

/// Turn Quick Unlock on (requires the master password, and on iPhone a
/// successful Face ID / passcode check) or off (deletes the stored key
/// immediately).
#[tauri::command]
async fn set_quick_unlock(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    password: Option<String>,
) -> CmdResult<()> {
    let password = Zeroizing::new(password.unwrap_or_default());
    let dir = app_data(&app)?;
    if !enabled {
        let id = with_vault!(state, v => Ok::<_, String>(v.vault_id().to_string()))?;
        quick_unlock::set_marker(&dir, &id, false)?;
        return quick_unlock::delete(&id);
    }
    // Re-check the master password before storing anything.
    let (id, key) = with_vault!(state, v => {
        v.key_bundle().unlock(&password).map_err(friendly)?;
        Ok::<_, String>((v.vault_id().to_string(), v.export_data_key()))
    })?;
    device_auth(&app, "Turn on quick unlock for rContact").await?;
    quick_unlock::store(&id, &key)?;
    quick_unlock::set_marker(&dir, &id, true)
}

/// Unlock a vault with the key from the OS credential store (after Face ID /
/// passcode on iPhone).
#[tauri::command]
async fn quick_unlock_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<VaultInfo> {
    let p = checked_vault_path(&app, &path)?;
    let id = Vault::peek_vault_id(&p).map_err(friendly)?;
    if !quick_unlock::enabled_ids(&app_data(&app)?).contains(&id) {
        return Err("Quick Unlock is not turned on for this vault.".into());
    }
    device_auth(&app, "Unlock your rContact vault").await?;
    state.lock_all().await;
    let v = blocking(move || -> CmdResult<Vault> {
        let key = quick_unlock::load(&id)?;
        open_with_stored_key(&p, &key)
    })
    .await??;
    let i = info(&v);
    state.set_vault(v).await;
    live_sync::restart(&app).await;
    Ok(i)
}

fn open_with_stored_key(p: &Path, key: &[u8]) -> CmdResult<Vault> {
    let mut v = Vault::open_with_key(p, key).map_err(|e| match e {
        rcontact_core::Error::WrongPassword => {
            "The saved Quick Unlock key no longer matches — please use your master password."
                .to_string()
        }
        other => friendly(other),
    })?;
    purge_expired_trash(&mut v);
    Ok(v)
}

/// Set (pin = Some, requires the master password) or remove (pin = None) the
/// app PIN for the open vault on this device.
#[tauri::command]
async fn set_unlock_pin(
    app: AppHandle,
    state: State<'_, AppState>,
    password: Option<String>,
    pin: Option<String>,
) -> CmdResult<()> {
    let password = Zeroizing::new(password.unwrap_or_default());
    let dir = app_data(&app)?;
    let Some(pin) = pin.map(Zeroizing::new) else {
        let id = with_vault!(state, v => Ok::<_, String>(v.vault_id().to_string()))?;
        quick_unlock::set_pin_marker(&dir, &id, false)?;
        return quick_unlock::delete_pin(&id);
    };
    quick_unlock::check_pin(&pin)?;
    let (id, key) = with_vault!(state, v => {
        v.key_bundle().unlock(&password).map_err(friendly)?;
        Ok::<_, String>((v.vault_id().to_string(), v.export_data_key()))
    })?;
    let id2 = id.clone();
    blocking(move || quick_unlock::store_pin(&id2, &pin, &key)).await??;
    quick_unlock::set_pin_marker(&dir, &id, true)
}

/// Unlock a vault with its app PIN. Too many wrong PINs delete the PIN.
#[tauri::command]
async fn pin_unlock_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    pin: String,
) -> CmdResult<VaultInfo> {
    let pin = Zeroizing::new(pin);
    let p = checked_vault_path(&app, &path)?;
    let id = Vault::peek_vault_id(&p).map_err(friendly)?;
    let dir = app_data(&app)?;
    if !quick_unlock::pin_enabled(&dir, &id) {
        return Err("PIN unlock is not turned on for this vault.".into());
    }
    let id2 = id.clone();
    let key = blocking(move || -> CmdResult<_> {
        let bundle = quick_unlock::load_pin_bundle(&id2)?;
        quick_unlock::unwrap_with_pin(&id2, &pin, &bundle)
    })
    .await??;
    let Some(key) = key else {
        let used = quick_unlock::record_pin_failure(&dir, &id)?;
        if used >= quick_unlock::PIN_MAX_ATTEMPTS {
            quick_unlock::set_pin_marker(&dir, &id, false)?;
            quick_unlock::delete_pin(&id)?;
            return Err(
                "Too many wrong PINs — PIN unlock was turned off. Please use your master password."
                    .into(),
            );
        }
        let left = quick_unlock::PIN_MAX_ATTEMPTS - used;
        return Err(format!(
            "Wrong PIN — {left} attempt{} left before the PIN is turned off.",
            if left == 1 { "" } else { "s" }
        ));
    };
    quick_unlock::reset_pin_failures(&dir, &id)?;
    state.lock_all().await;
    let v = blocking(move || open_with_stored_key(&p, &key)).await??;
    let i = info(&v);
    state.set_vault(v).await;
    live_sync::restart(&app).await;
    Ok(i)
}

/// Copy to the clipboard, then clear it after `clear_after_secs` if it still
/// holds the same text (so we never wipe something the user copied since).
///
/// The delay is capped at [`MAX_CLIPBOARD_SECS`]; `0` means "use the cap".
/// Locking the vault also wipes the copied secret if it is still there.
#[tauri::command]
async fn copy_secret(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
    clear_after_secs: u64,
) -> CmdResult<()> {
    put_secret_on_clipboard(&app, &state, Zeroizing::new(text), clear_after_secs)
}

/// Copy `text` and schedule the auto-clear (shared by `copy_secret` and
/// `copy_pairing_code`).
fn put_secret_on_clipboard(
    app: &AppHandle,
    state: &AppState,
    text: Zeroizing<String>,
    clear_after_secs: u64,
) -> CmdResult<()> {
    app.clipboard()
        .write_text(text.to_string())
        .map_err(|e| e.to_string())?;
    state.touch();
    state.remember_clipboard_secret(&text);
    let secs = clipboard_clear_secs(clear_after_secs);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        clear_clipboard_if_unchanged(&app2, &text);
    });
    Ok(())
}

/// Longest a copied secret may stay on the clipboard.
const MAX_CLIPBOARD_SECS: u64 = 120;

fn clipboard_clear_secs(requested: u64) -> u64 {
    if requested == 0 {
        MAX_CLIPBOARD_SECS
    } else {
        requested.min(MAX_CLIPBOARD_SECS)
    }
}

// ------------------------------------------------------------------ import

#[cfg(desktop)]
#[tauri::command]
async fn import_mdb(
    app: AppHandle,
    state: State<'_, AppState>,
    source_path: String,
    name: String,
    password: String,
) -> CmdResult<ImportOutcome> {
    let password = Zeroizing::new(password);
    check_new_password(&password)?;
    let dir = vault_dir(&app)?;
    let out = blocking(
        move || -> Result<(Vault, rcontact_import::ImportStats), String> {
            let src = PathBuf::from(&source_path);
            let raw = if src.is_dir() {
                rcontact_import::read_csv_dir(&src)
            } else {
                rcontact_import::read_mdb(&src)
            }
            .map_err(|e| e.to_string())?;
            let source_name = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("METZ")
                .to_string();
            let result =
                rcontact_import::convert(&raw, &source_name, false).map_err(|e| e.to_string())?;
            drop(raw);
            let path = new_vault_path(&dir, &name);
            let mut v = Vault::create_with_kdf(&path, &name, &password, KdfParams::recommended())
                .map_err(friendly)?;
            let stats = rcontact_import::import_into_vault(&mut v, result, Some(&name))
                .map_err(|e| e.to_string())?;
            Ok((v, stats))
        },
    )
    .await??;
    let (v, stats) = out;
    let vault = info(&v);
    state.set_vault(v).await;
    Ok(ImportOutcome { stats, vault })
}

#[cfg(mobile)]
#[tauri::command]
async fn import_mdb(
    app: AppHandle,
    state: State<'_, AppState>,
    source_path: String,
    name: String,
    password: String,
) -> CmdResult<()> {
    let _ = (app, state, source_path, name, password);
    Err("Importing .MDB files is desktop-only. Import on the Windows/Mac app, then use Add Synced Vault on your iPhone.".into())
}

// ------------------------------------------------------------------ sync

#[tauri::command]
async fn get_sync_config(state: State<'_, AppState>) -> CmdResult<Option<SyncConfigView>> {
    with_vault!(state, v => Ok(v
        .sync_config()
        .map_err(friendly)?
        .map(|c| SyncConfigView { server_url: c.server_url.clone(), has_token: !c.token.is_empty() })))
}

#[tauri::command]
async fn set_sync_config(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    token: String,
) -> CmdResult<()> {
    let saved: CmdResult<()> = with_vault!(state, v => {
        let token = if token.trim().is_empty() {
            v.sync_config().map_err(friendly)?.map(|c| c.token.clone()).unwrap_or_default()
        } else {
            sync::sanitize_sync_token(&token).map_err(friendly)?
        };
        if token.is_empty() {
            return Err("Please enter the sync token.".into());
        }
        let cfg = SyncConfig { server_url: server_url.trim().trim_end_matches('/').to_string(), token };
        SyncClient::from_config(&cfg).map_err(friendly)?; // validates the URL
        v.set_sync_config(&cfg).map_err(friendly)
    });
    saved?;
    // New server / token: restart the live-sync watcher with the new settings.
    live_sync::restart(&app).await;
    Ok(())
}

#[tauri::command]
async fn sync_now(state: State<'_, AppState>) -> CmdResult<SyncReport> {
    let _running = state.live.begin_manual();
    let mut guard = state.vault.lock().await;
    let v = guard.as_mut().ok_or("Vault is locked")?;
    let cfg = v
        .sync_config()
        .map_err(friendly)?
        .ok_or("Sync is not set up for this vault yet")?;
    let client = SyncClient::from_config(&cfg).map_err(friendly)?;
    let report = sync::sync_vault(v, &client).await.map_err(friendly)?;
    // A good sync proves the token works: let a sleeping live-sync watcher retry now.
    state.live.wake();
    Ok(report)
}

#[tauri::command]
async fn join_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    server_url: String,
    token: String,
    vault_id: String,
    password: String,
    name: String,
) -> CmdResult<VaultInfo> {
    let vault_id = vault_id.trim().to_string();
    if !sync::valid_vault_id(&vault_id) {
        return Err(
            "That vault ID doesn't look right — copy it again from Settings on the other device."
                .into(),
        );
    }
    let cfg = SyncConfig {
        server_url: server_url.trim().trim_end_matches('/').to_string(),
        token: sync::sanitize_sync_token(&token).map_err(friendly)?,
    };
    join_remote(
        &app,
        &state,
        cfg,
        &vault_id,
        Zeroizing::new(password),
        &name,
    )
    .await
}

/// Create the local vault file for `vault_id` from the sync server (key bundle
/// and all records), unlocked with the master password. Shared by the manual
/// "Add Synced Vault" form and the QR / setup-code flow.
async fn join_remote(
    app: &AppHandle,
    state: &AppState,
    cfg: SyncConfig,
    vault_id: &str,
    password: Zeroizing<String>,
    name: &str,
) -> CmdResult<VaultInfo> {
    let dir = vault_dir(app)?;
    if local_vault_with_id(&dir, vault_id).is_some() {
        return Err("This vault is already on this device — pick it from the vault list and unlock it. (To change its sync settings, use Settings → Sync.)".into());
    }
    let path = new_vault_path(&dir, name);
    state.lock_all().await;
    match sync::join_vault(&path, vault_id, &password, &cfg).await {
        Ok((v, _report)) => {
            let i = info(&v);
            state.set_vault(v).await;
            live_sync::restart(app).await;
            Ok(i)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&path); // don't leave a half-made vault behind
            Err(friendly(e))
        }
    }
}

/// A vault file in `dir` that already holds `vault_id`, if any.
fn local_vault_with_id(dir: &Path, vault_id: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("vault"))
        .find(|p| Vault::peek_vault_id(p).is_ok_and(|id| id == vault_id))
}

// ------------------------------------------------------------------ pairing (QR / setup code)

/// What the pairing dialog on a device that already has the vault shows.
#[derive(Serialize)]
struct PairingView {
    /// `data:image/svg+xml;base64,…` QR code (rendered locally).
    qr: String,
    vault_name: String,
    server_url: String,
}

/// What a scanned / pasted setup code says — the token is deliberately not
/// included; the Rust side re-parses the code itself when it is used.
#[derive(Serialize)]
struct PairingPreview {
    server_url: String,
    vault_id: String,
    vault_name: String,
}

/// Pairing payload of the open vault (needs sync to be set up first).
fn pairing_payload(v: &Vault) -> CmdResult<PairingPayload> {
    let cfg = v.sync_config().map_err(friendly)?.ok_or(
        "Set up the sync server address and token first (Settings → Sync), then pair a device.",
    )?;
    PairingPayload::new(&cfg.server_url, v.vault_id(), &v.meta().name, &cfg.token).map_err(friendly)
}

#[tauri::command]
async fn pairing_info(state: State<'_, AppState>) -> CmdResult<PairingView> {
    with_vault!(state, v => {
        let p = pairing_payload(v)?;
        let uri = Zeroizing::new(p.to_uri());
        Ok(PairingView {
            qr: pairing::qr_svg_data_uri(&uri)?,
            vault_name: p.vault_name.clone(),
            server_url: p.server_url.clone(),
        })
    })
}

/// "Copy Setup Code": same clipboard auto-clear and wipe-on-lock as passwords.
#[tauri::command]
async fn copy_pairing_code(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    let uri = with_vault!(state, v => pairing_payload(v).map(|p| Zeroizing::new(p.to_uri())))?;
    put_secret_on_clipboard(&app, &state, uri, 60)
}

#[tauri::command]
fn preview_pairing_code(code: String) -> CmdResult<PairingPreview> {
    let code = Zeroizing::new(code);
    let p = PairingPayload::parse(&code).map_err(friendly)?;
    Ok(PairingPreview {
        server_url: p.server_url.clone(),
        vault_id: p.vault_id.clone(),
        vault_name: p.vault_name.clone(),
    })
}

/// New device: pull the encrypted vault named by the setup code and unlock it
/// with the master password (the only thing the user has to type).
#[tauri::command]
async fn join_vault_from_code(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
    password: String,
    name: String,
) -> CmdResult<VaultInfo> {
    let code = Zeroizing::new(code);
    let p = PairingPayload::parse(&code).map_err(friendly)?;
    let name = if name.trim().is_empty() {
        p.vault_name.clone()
    } else {
        name
    };
    let cfg = SyncConfig {
        server_url: p.server_url.clone(),
        token: p.token.clone(),
    };
    join_remote(
        &app,
        &state,
        cfg,
        &p.vault_id,
        Zeroizing::new(password),
        &name,
    )
    .await
}

// ------------------------------------------------------------------ invite codes

/// What an applied invite looks like to the UI (never includes the token).
#[derive(Serialize)]
struct AppliedInvite {
    server_url: String,
    vault_id: String,
    label: Option<String>,
}

#[derive(Serialize)]
struct InviteOutcome {
    invite: AppliedInvite,
    /// The vault as it is now (new `vault_id`, sync on).
    vault: VaultInfo,
    /// The first sync; `None` when it failed (see `sync_error`).
    report: Option<SyncReport>,
    /// Set when the invite was applied but the first sync could not finish —
    /// the vault is connected and will keep retrying.
    sync_error: Option<String>,
}

/// One-step setup: take a `rvault-invite:v1:…` code from a sync-server admin.
///
/// The (never-synced) open vault adopts the invite's vault id, stores the
/// server address + token, and immediately pushes every contact. The master
/// password is needed because the vault id is bound into the encryption
/// (see `Vault::adopt_sync_invite`).
#[tauri::command]
async fn apply_sync_invite(
    app: AppHandle,
    state: State<'_, AppState>,
    invite_code: String,
    password: String,
) -> CmdResult<InviteOutcome> {
    let code = Zeroizing::new(invite_code);
    let password = Zeroizing::new(password);
    let invite = sync::parse_sync_invite(&code).map_err(friendly)?;
    if password.is_empty() {
        return Err("Type your master password to connect this vault.".into());
    }
    let dir = app_data(&app)?;
    {
        // Another vault file on this device must not already hold that id.
        let vaults = vault_dir(&app)?;
        let current = with_vault!(state, v => Ok::<_, String>(v.path().to_path_buf()))?;
        if let Some(other) = local_vault_with_id(&vaults, &invite.vault_id) {
            if other != current {
                return Err("This invite's vault is already on this device — lock this one and unlock the other from the vault list.".into());
            }
        }
    }
    let old_id = {
        state.touch();
        let mut guard = state.vault.lock().await;
        let v = guard.as_mut().ok_or("Vault is locked")?;
        let old_id = v.vault_id().to_string();
        v.adopt_sync_invite(&invite, &password).map_err(friendly)?;
        old_id
    };
    // Keychain shortcuts were filed under the old vault id: turn them off so
    // nothing stale is left behind (turn them on again under Security).
    let _ = quick_unlock::clear_all(&dir, &old_id);
    // Point the live-sync watcher at the new vault id / server.
    live_sync::restart(&app).await;

    let (vault, report, sync_error) = {
        let _running = state.live.begin_manual();
        let mut guard = state.vault.lock().await;
        let v = guard.as_mut().ok_or("Vault is locked")?;
        let result = match SyncClient::from_config(&invite.sync_config()) {
            Ok(client) => sync::sync_vault(v, &client).await,
            Err(e) => Err(e),
        };
        let vault = info(v);
        match result {
            Ok(r) => {
                state.live.wake();
                (vault, Some(r), None)
            }
            Err(e) => (vault, None, Some(friendly(e))),
        }
    };
    Ok(InviteOutcome {
        invite: AppliedInvite {
            server_url: invite.server_url.clone(),
            vault_id: invite.vault_id.clone(),
            label: invite.label.clone(),
        },
        vault,
        report,
        sync_error,
    })
}

/// Existing vault: take the sync server address + token from a setup code
/// (only if the code is for this very vault).
#[tauri::command]
async fn apply_pairing_code(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
) -> CmdResult<()> {
    let code = Zeroizing::new(code);
    let p = PairingPayload::parse(&code).map_err(friendly)?;
    let applied: CmdResult<()> = with_vault!(state, v => {
        if p.vault_id != v.vault_id() {
            return Err("This setup code is for a different vault. To add that vault to this device, lock this one and use “Connect to an existing vault” on the lock screen.".into());
        }
        let cfg = SyncConfig {
            server_url: p.server_url.clone(),
            token: sync::sanitize_sync_token(&p.token).map_err(friendly)?,
        };
        SyncClient::from_config(&cfg).map_err(friendly)?;
        v.set_sync_config(&cfg).map_err(friendly)
    });
    applied?;
    live_sync::restart(&app).await;
    Ok(())
}

/// Which kind of build this is, so the UI can hide desktop-only features
/// (importing .MDB files, saving backups with a file dialog, auto-update).
#[derive(Serialize)]
struct PlatformInfo {
    /// `"desktop"` or `"mobile"`.
    kind: &'static str,
    /// `"macos"`, `"windows"`, `"linux"`, `"ios"`, `"android"`.
    os: &'static str,
    mobile: bool,
}

#[tauri::command]
fn platform_info() -> PlatformInfo {
    PlatformInfo {
        kind: if cfg!(mobile) { "mobile" } else { "desktop" },
        os: std::env::consts::OS,
        mobile: cfg!(mobile),
    }
}

/// Whether the 🎤 search button should be shown (iPhone with Apple Speech available).
#[tauri::command]
async fn voice_search_available(
    app: tauri::AppHandle,
) -> Result<tauri_plugin_voice_search::Availability, String> {
    use tauri_plugin_voice_search::VoiceSearchExt;
    app.voice_search().available().map_err(|e| e.to_string())
}

/// Start dictating into the search box. Partial/final text and listening state are
/// streamed to `on_event`; nothing is stored or sent anywhere else.
#[tauri::command]
async fn voice_search_start(
    app: tauri::AppHandle,
    on_event: tauri::ipc::Channel<tauri_plugin_voice_search::VoiceEvent>,
) -> Result<(), String> {
    use tauri_plugin_voice_search::VoiceSearchExt;
    app.voice_search()
        .start(on_event)
        .map_err(|e| e.to_string())
}

/// Stop dictation now (second tap on the mic, or leaving the list).
#[tauri::command]
async fn voice_search_stop(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_voice_search::VoiceSearchExt;
    app.voice_search().stop().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init());
    // Auto-update + relaunch exist on desktop only (iOS uses TestFlight/App Store).
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    // Face ID / Touch ID prompts on iPhone (native Swift plugin, built by Xcode).
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_biometric::init());
    // Camera QR scanner for the "Scan Setup QR" pairing flow on iPhone.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    // Native voice search for the search box (iPhone; reports unavailable on desktop).
    let builder = builder.plugin(tauri_plugin_voice_search::init());
    builder
        .manage(AppState::default())
        .setup(|app| {
            spawn_auto_lock(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_vaults,
            create_vault,
            open_vault,
            lock_vault,
            touch_activity,
            vault_info,
            change_password,
            verify_vault_password,
            delete_vault,
            list_contacts,
            get_contact,
            save_contact,
            trash_contact,
            restore_contact,
            list_trashed,
            purge_contact,
            empty_trash,
            scan_notes,
            extract_credential,
            generate_password,
            generate_password_with,
            totp_code,
            share_targets,
            share_contact,
            export_vault_backup,
            quick_unlock_status,
            set_quick_unlock,
            quick_unlock_vault,
            set_unlock_pin,
            pin_unlock_vault,
            copy_secret,
            open_url,
            platform_info,
            voice_search_available,
            voice_search_start,
            voice_search_stop,
            updater::app_version,
            updater::check_for_update,
            updater::install_update,
            import_mdb,
            get_sync_config,
            set_sync_config,
            sync_now,
            join_vault,
            pairing_info,
            copy_pairing_code,
            preview_pairing_code,
            join_vault_from_code,
            apply_pairing_code,
            apply_sync_invite,
        ])
        .run(tauri::generate_context!())
        .expect("error while running rContact");
}

/// Normalise and validate a web address typed into a Login's Website field.
///
/// * trims whitespace; empty → error
/// * adds `https://` when there is no scheme (`www.example.com/home.htm`)
/// * only `http` and `https` are allowed — `file:`, `javascript:`, `mailto:`…
///   are rejected so a stored "website" can never launch something else.
pub fn normalize_web_url(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("No website entered.".into());
    }
    // `scheme:` without `//` (e.g. "javascript:alert(1)", "mailto:a@b")
    if let Some(colon) = trimmed.find(':') {
        let scheme = &trimmed[..colon];
        let looks_like_scheme = !scheme.is_empty()
            && scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        // `host:port` (e.g. "example.com:8080/x") is not a scheme.
        let is_port = trimmed[colon + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit());
        if looks_like_scheme && !is_port && !trimmed[colon..].starts_with("://") {
            let s = scheme.to_ascii_lowercase();
            if s != "http" && s != "https" {
                return Err(format!(
                    "Only http:// and https:// websites can be opened (got {s}:)."
                ));
            }
        }
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate)
        .map_err(|_| "That doesn't look like a valid web address.".to_string())?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(format!(
                "Only http:// and https:// websites can be opened (got {other}:)."
            ))
        }
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("That doesn't look like a valid web address.".to_string());
    }
    // Hand the OS the parser's canonical serialisation (lower-cased scheme and
    // host, percent-encoded, control characters stripped), never the raw text.
    Ok(parsed.into())
}

/// Open a Login's website in the system browser (macOS, Windows, Linux, iOS).
#[tauri::command]
async fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    let normalized = normalize_web_url(&url)?;
    tauri_plugin_opener::OpenerExt::opener(&app)
        .open_url(&normalized, None::<&str>)
        .map_err(|e| format!("Could not open the website: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_file_names_are_safe_and_unique() {
        let dir = std::env::temp_dir().join(format!("rcontact-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = new_vault_path(&dir, "Home Contacts/../x");
        assert_eq!(p.parent().unwrap(), dir);
        assert!(p
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("Home_Contacts"));
        std::fs::write(&p, b"x").unwrap();
        let p2 = new_vault_path(&dir, "Home Contacts/../x");
        assert_ne!(p, p2);
        assert_eq!(
            new_vault_path(&dir, "???").file_name().unwrap(),
            "vault.vault"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod url_tests {
    use super::normalize_web_url;

    #[test]
    fn adds_https_when_missing() {
        assert_eq!(
            normalize_web_url("www.example.com/home.htm").unwrap(),
            "https://www.example.com/home.htm"
        );
        assert_eq!(
            normalize_web_url("  www.example.com  ").unwrap(),
            "https://www.example.com/"
        );
        assert_eq!(
            normalize_web_url("example.com:8443/login").unwrap(),
            "https://example.com:8443/login"
        );
    }

    #[test]
    fn keeps_http_and_https() {
        assert_eq!(
            normalize_web_url("http://example.com").unwrap(),
            "http://example.com/"
        );
        assert_eq!(
            normalize_web_url("https://example.com/a?b=c").unwrap(),
            "https://example.com/a?b=c"
        );
        assert_eq!(
            normalize_web_url("HTTPS://Example.COM").unwrap(),
            "https://example.com/"
        );
        // Control characters / spaces never reach the OS opener raw.
        let n = normalize_web_url("https://example.com/a b\tc").unwrap();
        assert!(!n.contains(' ') && !n.contains('\t'), "{n}");
    }

    #[test]
    fn rejects_other_schemes_and_empty() {
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "file:///etc/passwd",
            "mailto:a@b.c",
            "ftp://example.com",
            "data:text/html,hi",
            "vbscript:msgbox(1)",
            "smb://server/share",
            "ms-settings:privacy",
            "shell:startup",
            "file://C:/Windows/System32/calc.exe",
            "https://",
            "",
            "   ",
        ] {
            assert!(
                normalize_web_url(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn backend_auto_lock_threshold() {
        assert!(!idle_expired(Duration::from_secs(60), BACKEND_AUTO_LOCK));
        assert!(!idle_expired(
            Duration::from_secs(10 * 60),
            BACKEND_AUTO_LOCK
        ));
        assert!(idle_expired(BACKEND_AUTO_LOCK, BACKEND_AUTO_LOCK));
        assert!(idle_expired(Duration::MAX, BACKEND_AUTO_LOCK));
        // The backstop must never fire before the UI's 10-minute lock.
        assert!(BACKEND_AUTO_LOCK > Duration::from_secs(10 * 60));
    }

    #[test]
    fn activity_resets_idle_timer() {
        let s = AppState::default();
        if let Ok(mut t) = s.last_activity.lock() {
            *t = Instant::now()
                .checked_sub(Duration::from_secs(3600))
                .unwrap_or_else(Instant::now);
        }
        if s.idle_for() < BACKEND_AUTO_LOCK {
            return; // machine booted < 1 h ago: can't back-date an Instant
        }
        s.touch();
        assert!(!idle_expired(s.idle_for(), BACKEND_AUTO_LOCK));
    }

    #[test]
    fn clipboard_secret_is_remembered_once() {
        let s = AppState::default();
        s.remember_clipboard_secret("hunter2");
        assert_eq!(
            s.take_clipboard_secret().as_deref().map(String::as_str),
            Some("hunter2")
        );
        assert!(s.take_clipboard_secret().is_none());
    }

    #[test]
    fn clipboard_delay_is_capped() {
        assert_eq!(clipboard_clear_secs(30), 30);
        assert_eq!(clipboard_clear_secs(0), MAX_CLIPBOARD_SECS);
        assert_eq!(clipboard_clear_secs(u64::MAX), MAX_CLIPBOARD_SECS);
    }

    #[test]
    fn delete_only_accepts_vault_files_directly_in_the_vault_folder() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("vaults");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let inside = dir.join("a.vault");
        std::fs::write(&inside, b"x").unwrap();
        assert!(vault_path_in_dir(&dir, &inside));
        // Wrong extension.
        let txt = dir.join("a.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(!vault_path_in_dir(&dir, &txt));
        // Outside the folder.
        let outside = root.path().join("b.vault");
        std::fs::write(&outside, b"x").unwrap();
        assert!(!vault_path_in_dir(&dir, &outside));
        // `..` escape.
        assert!(!vault_path_in_dir(&dir, &dir.join("..").join("b.vault")));
        // Sub-folder of the vault folder.
        let nested = sub.join("c.vault");
        std::fs::write(&nested, b"x").unwrap();
        assert!(!vault_path_in_dir(&dir, &nested));
        // Symlinked parent pointing outside.
        #[cfg(unix)]
        {
            let link = dir.join("link");
            std::os::unix::fs::symlink(root.path(), &link).unwrap();
            assert!(!vault_path_in_dir(&dir, &link.join("b.vault")));
        }
    }

    #[test]
    fn new_passwords_need_eight_chars() {
        assert!(check_new_password("short").is_err());
        assert!(check_new_password("1234567").is_err());
        assert!(check_new_password("12345678").is_ok());
    }
}
