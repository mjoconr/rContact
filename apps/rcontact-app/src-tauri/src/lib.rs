//! Tauri 2 backend: exposes the encrypted vault to the React UI.
//!
//! Only the currently unlocked vault is held in memory (behind a mutex);
//! locking drops it, which zeroizes the vault key.
//!
//! Locking has two tiers:
//! * **The vault** locks when the app quits and, by default, when a new local
//!   calendar day starts (or, if the user picks it, after an idle timeout).
//! * **Login passwords** never reach the web view inside contacts (they are
//!   masked, see [`rcontact_core::redact`]). Showing or copying one needs a
//!   fresh Face ID / Touch ID / app PIN confirmation every time on devices
//!   that have one, or the master password at most every
//!   `secret_unlock_minutes` elsewhere. Enforced here in Rust:
//!   `reveal_login_password` / `copy_login_password` fail with
//!   [`SECRET_AUTH_REQUIRED`] until `authorize_secret_access` succeeds.

mod address_lookup;
#[cfg(desktop)]
mod desktop_shell;
mod linked_session;
mod live_sync;
mod mobile_files;
mod pairing;
mod quick_unlock;
mod remote_wipe;
mod sharing;
mod updater;
mod vaults;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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

use chrono::Datelike as _;
use rcontact_core::lock::{self, LocalDay, LockMode, LockSettings};
use rcontact_core::password::PasswordOptions;
use rcontact_core::redact;
use rcontact_core::totp::{self, TotpCode};
use rcontact_core::{password, Contact, Vault};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

/// The **Rust side** locks the vault on its own this long after the web view
/// should have (idle timeout reached, or a new day started), so a frozen,
/// hidden or compromised web view can't keep the vault open.
const BACKEND_GRACE: Duration = Duration::from_secs(60);
/// How often the backend checks whether the vault should lock.
const AUTO_LOCK_TICK: Duration = Duration::from_secs(15);
/// Error returned by `reveal_login_password` / `copy_login_password` until the
/// user confirms with Face ID / Touch ID / PIN / master password
/// (`authorize_secret_access`).
const SECRET_AUTH_REQUIRED: &str = "SECRET_AUTH_REQUIRED";
/// A Face ID / Touch ID / PIN confirmation allows one Show / Copy of one
/// login's password, used within this time.
const SECRET_PERMIT_TTL: Duration = Duration::from_secs(15);

/// How access to login passwords is confirmed on this device for the open vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum SecretAuthMode {
    /// An interactive OS prompt: Touch ID / Apple Watch on a Mac, Face ID /
    /// device passcode on iPhone and iPad. Every access is confirmed.
    Biometric,
    /// The app PIN for this vault on this device. Every access is confirmed.
    Pin,
    /// No interactive fast unlock (Windows / Linux without a PIN, a Mac
    /// without Touch ID or Watch): the master password opens a time window.
    Password,
}

impl SecretAuthMode {
    fn fast(self) -> bool {
        self != SecretAuthMode::Password
    }
}

/// Who may see login passwords right now. Cleared whenever the vault locks.
#[derive(Debug, Default)]
struct SecretAuth {
    /// One-shot permit for one login (fast unlock tier).
    permit: Option<(String, Instant)>,
    /// Master-password window (password tier).
    unlocked_until: Option<Instant>,
}

impl SecretAuth {
    fn grant_permit(&mut self, login_id: &str, now: Instant) {
        self.permit = Some((login_id.to_string(), now + SECRET_PERMIT_TTL));
    }

    fn grant_window(&mut self, now: Instant, minutes: u32) {
        let mins = u64::from(lock::clamp_minutes(minutes));
        self.unlocked_until = Some(now + Duration::from_secs(mins * 60));
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    /// Time left in the master-password window, if it is open.
    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.unlocked_until
            .and_then(|t| t.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    /// May the password of login `login_id` be shown / copied now? A matching,
    /// unexpired permit is used up. With fast unlock (`fast`) only a permit
    /// counts; otherwise an open master-password window does too.
    fn allow(&mut self, login_id: &str, fast: bool, now: Instant) -> bool {
        match &self.permit {
            Some((_, exp)) if now >= *exp => self.permit = None,
            Some((pid, _)) if pid == login_id => {
                self.permit = None;
                return true;
            }
            _ => {}
        }
        !fast && self.remaining(now).is_some()
    }
}

/// The local calendar date of `t`.
fn local_day_at(t: chrono::DateTime<chrono::Local>) -> LocalDay {
    let d = t.date_naive();
    (d.year(), d.month(), d.day())
}

/// Today's local calendar date.
fn today() -> LocalDay {
    local_day_at(chrono::Local::now())
}
/// Minimum length for a *new* master password (create / import / change).
const MIN_NEW_PASSWORD_CHARS: usize = 8;

struct AppState {
    vault: Mutex<Option<Vault>>,
    /// Linked shared vaults unlocked with the main vault (zeroized on lock).
    /// A std mutex so the main vault's tokio guard can be held while reading
    /// linked vaults without awaiting (Vault is not Sync).
    linked: StdMutex<HashMap<String, Vault>>,
    /// Linked vaults that could not be opened on this device.
    link_notices: StdMutex<Vec<rcontact_core::links::LinkNotice>>,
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
    /// Idle minutes before auto-lock (from the vault's lock settings).
    auto_lock_minutes: AtomicU32,
    /// `true` = lock on a new calendar day (default); `false` = idle timeout.
    lock_daily: AtomicBool,
    /// Local date the open vault was unlocked on.
    unlocked_on: StdMutex<Option<LocalDay>>,
    /// Master-password window for login passwords, in minutes.
    secret_unlock_minutes: AtomicU32,
    secret_auth: StdMutex<SecretAuth>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            vault: Mutex::new(None),
            linked: StdMutex::new(HashMap::new()),
            link_notices: StdMutex::new(Vec::new()),
            share_keys: Mutex::new(HashMap::new()),
            last_activity: StdMutex::new(Instant::now()),
            clipboard_secret: StdMutex::new(None),
            live: live_sync::LiveSync::default(),
            auto_lock_minutes: AtomicU32::new(lock::DEFAULT_AUTO_LOCK_MINUTES),
            lock_daily: AtomicBool::new(true),
            unlocked_on: StdMutex::new(None),
            secret_unlock_minutes: AtomicU32::new(lock::DEFAULT_SECRET_UNLOCK_MINUTES),
            secret_auth: StdMutex::new(SecretAuth::default()),
        }
    }
}

impl AppState {
    async fn set_vault(&self, v: Vault) {
        self.live.stop(); // never keep watching the vault being replaced
        if let Ok(mut g) = self.linked.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.link_notices.lock() {
            g.clear();
        }
        self.share_keys.lock().await.clear();
        self.apply_lock_settings(&v.lock_settings().unwrap_or_default());
        self.with_secret_auth(SecretAuth::clear);
        *self.vault.lock().await = Some(v);
        self.touch();
        if let Ok(mut d) = self.unlocked_on.lock() {
            *d = Some(today());
        }
    }

    async fn lock_all(&self) {
        // Stop the live-sync watcher first so it can never outlive the vault
        // (and can't make the lock wait for a network round trip).
        self.live.stop();
        *self.vault.lock().await = None;
        if let Ok(mut g) = self.linked.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.link_notices.lock() {
            g.clear();
        }
        self.share_keys.lock().await.clear();
        self.with_secret_auth(SecretAuth::clear);
        if let Ok(mut d) = self.unlocked_on.lock() {
            *d = None;
        }
    }

    /// Lock mode, idle minutes and the password window from the lock settings.
    fn apply_lock_settings(&self, s: &LockSettings) {
        self.auto_lock_minutes
            .store(lock::clamp_minutes(s.auto_lock_minutes), Ordering::Relaxed);
        self.lock_daily
            .store(s.lock_mode == LockMode::Daily, Ordering::Relaxed);
        self.secret_unlock_minutes.store(
            lock::clamp_minutes(s.secret_unlock_minutes),
            Ordering::Relaxed,
        );
    }

    fn with_secret_auth<T>(&self, f: impl FnOnce(&mut SecretAuth) -> T) -> T {
        match self.secret_auth.lock() {
            Ok(mut a) => f(&mut a),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }

    /// Idle time after which the backend locks (idle mode): the UI's timeout
    /// plus [`BACKEND_GRACE`].
    fn backend_limit(&self) -> Duration {
        let mins = u64::from(self.auto_lock_minutes.load(Ordering::Relaxed));
        Duration::from_secs(mins * 60) + BACKEND_GRACE
    }

    /// Why the open vault should lock now, if it should. `day_ago_grace` is
    /// the local date [`BACKEND_GRACE`] ago, so the web view gets a minute to
    /// save and lock cleanly after midnight before the backend steps in.
    fn lock_due(&self, day_ago_grace: LocalDay) -> Option<&'static str> {
        if self.lock_daily.load(Ordering::Relaxed) {
            let unlocked_on = self.unlocked_on.lock().ok().and_then(|d| *d)?;
            lock::is_new_day(unlocked_on, day_ago_grace).then_some("new-day")
        } else {
            idle_expired(self.idle_for(), self.backend_limit()).then_some("idle")
        }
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

/// Background task (backstop for the web view): lock the vault a minute after
/// a new local day starts (daily mode) or a minute after the idle timeout
/// (idle mode), and tell the UI (`vault-locked` event, payload `"new-day"` or
/// `"idle"`) so it shows the lock screen.
fn spawn_auto_lock(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(AUTO_LOCK_TICK).await;
            let state = app.state::<AppState>();
            let grace = chrono::Duration::from_std(BACKEND_GRACE).unwrap_or_default();
            let Some(reason) = state.lock_due(local_day_at(chrono::Local::now() - grace)) else {
                continue;
            };
            let was_open = state.vault.lock().await.is_some();
            if was_open {
                lock_and_wipe(&app, &state).await;
                let _ = app.emit("vault-locked", reason);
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
struct VaultInfo {
    path: String,
    vault_id: String,
    name: String,
    custom_labels: Vec<String>,
    contact_count: usize,
    /// Contacts in Recently Deleted.
    trash_count: usize,
    has_sync: bool,
    /// Server records the last completed sync had to reject (0 = clean).
    sync_rejected: usize,
    /// Stored records this device could not load (damaged, or a record type
    /// from a newer rContact). They are kept untouched; the UI warns about them.
    quarantined: Vec<rcontact_core::vault::QuarantinedRecord>,
    /// Linked shared vaults (unlocked or not).
    #[serde(default)]
    linked_vaults: Vec<linked_session::LinkedVaultView>,
    /// Linked vaults that could not be opened on this device.
    #[serde(default)]
    link_notices: Vec<rcontact_core::links::LinkNotice>,
    /// `owner` or `member` for this vault's sync token.
    #[serde(default)]
    sync_role: String,
    /// Member vaults hide the file path in the UI.
    #[serde(default)]
    hide_path: bool,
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
        path: plain_path_string(v.path()),
        vault_id: v.vault_id().to_string(),
        name: v.meta().name.clone(),
        custom_labels: v.meta().custom_labels.clone(),
        contact_count: v.contact_count(),
        trash_count: v.trash_count(),
        has_sync: v.sync_config().ok().flatten().is_some(),
        sync_rejected: v.last_sync_rejected().unwrap_or(0),
        quarantined: v.quarantined_records().to_vec(),
        linked_vaults: Vec::new(),
        link_notices: Vec::new(),
        sync_role: v
            .sync_role()
            .map(|r| r.as_str().to_string())
            .unwrap_or_else(|_| "owner".into()),
        hide_path: v.sync_role().map(|r| r.is_member()).unwrap_or(false),
    }
}

async fn session_info(state: &AppState) -> CmdResult<VaultInfo> {
    let mut i = {
        let g = state.vault.lock().await;
        let v = g.as_ref().ok_or("Vault is locked")?;
        info(v)
    };
    {
        let g = state.vault.lock().await;
        let v = g.as_ref().ok_or("Vault is locked")?;
        let linked = state.linked.lock().unwrap();
        i.contact_count = rcontact_core::links::combined_contact_count(v, &linked);
        i.trash_count = rcontact_core::links::combined_trash_count(v, &linked);
    }
    i.has_sync = linked_session::any_sync_configured(state).await;
    i.linked_vaults = linked_session::linked_views(state).await;
    i.link_notices = linked_session::notices(state).await;
    Ok(i)
}

async fn finish_unlock(app: &AppHandle, state: &AppState) -> CmdResult<VaultInfo> {
    linked_session::unlock_linked_for_open_vault(app, state).await?;
    remote_wipe::check_open_vaults(app, state).await?;
    live_sync::restart(app).await;
    let i = session_info(state).await?;
    sharing::remember_role(app, &i);
    Ok(i)
}

/// Permanently remove contacts that have sat in Recently Deleted for longer
/// than the retention period. Runs right after a vault is unlocked; a failure
/// here must never stop the vault from opening.
fn purge_expired_trash(v: &mut Vault) {
    let _ = v.purge_expired_trash(rcontact_core::vault::TRASH_RETENTION_DAYS);
}

/// A path as plain text for the UI, without the Windows verbatim prefix
/// (\\?\C:\x becomes C:\x, and \\?\UNC\srv\share\x becomes \\srv\share\x).
/// std::fs::canonicalize returns verbatim paths on Windows, while paths built
/// from the app data folder are not, so the same vault file would otherwise
/// have two different spellings and the vault picker could not find the open one.
fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

fn plain_path_string(p: &Path) -> String {
    strip_verbatim_prefix(&p.display().to_string())
}

/// Comparison key for "is this the same file path?": no verbatim prefix, one
/// kind of separator, no trailing separator, and (for Windows-style paths,
/// which are case-insensitive) lower case.
fn path_key(path: &str) -> String {
    let mut s = strip_verbatim_prefix(path).replace('\\', "/");
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    let b = s.as_bytes();
    let windows_style =
        (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || s.starts_with("//");
    if windows_style {
        s = s.to_lowercase();
    }
    s
}

fn same_path(a: &Path, b: &Path) -> bool {
    path_key(&a.display().to_string()) == path_key(&b.display().to_string())
}

/// The folder holding the vault files. It is canonicalized (without the
/// Windows verbatim prefix) so every path derived from it (the list of
/// vaults, new vaults and the path of the open vault) is spelled the same way.
fn vault_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("vaults");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(match dir.canonicalize() {
        Ok(c) => PathBuf::from(plain_path_string(&c)),
        Err(_) => dir,
    })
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

/// Only allow opening vault files that live in our vault directory or, on a
/// computer, files the user added with "Open Existing Vault…".
fn checked_vault_path(app: &AppHandle, path: &str) -> CmdResult<PathBuf> {
    let dir = vault_dir(app)?.canonicalize().map_err(|e| e.to_string())?;
    let p = Path::new(path)
        .canonicalize()
        .map_err(|_| "Vault file not found".to_string())?;
    if p.extension().and_then(|e| e.to_str()) != Some("vault") {
        return Err("That file is not an rContact vault".into());
    }
    if p.parent() == Some(dir.as_path()) {
        return Ok(p);
    }
    if cfg!(desktop) {
        let reg = {
            let _g = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            vaults::load(&app_data(app)?)
        };
        if vaults::allowed(&reg, &dir, &p) {
            return Ok(p);
        }
    }
    Err(
        "That file is not in the rContact vault list — add it with Open Existing Vault… first."
            .into(),
    )
}

/// Serialises reads and writes of the vault list file (`vaults.json`).
static REGISTRY_LOCK: StdMutex<()> = StdMutex::new(());

/// Load the vault list (setting it up on first use), run `f`, and save the
/// list if `f` (or the first-run setup) changed it.
fn update_registry<T>(
    app: &AppHandle,
    f: impl FnOnce(&mut vaults::Registry, &Path) -> T,
) -> CmdResult<T> {
    let _g = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_dir(app)?;
    let data = app_data(app)?;
    let mut reg = vaults::load(&data);
    let before = reg.clone();
    vaults::migrate(&mut reg, &dir);
    let out = f(&mut reg, &dir);
    if reg != before {
        vaults::save(&data, &reg).map_err(|e| format!("Could not save the vault list: {e}"))?;
    }
    Ok(out)
}

/// A vault was unlocked: remember it as the last one, with its id and name.
/// Never stops the vault from opening.
fn remember_open(app: &AppHandle, i: &VaultInfo) {
    let key = vaults::key(Path::new(&i.path));
    if let Err(e) = update_registry(app, |r, _| {
        vaults::record_opened(r, &key, &i.vault_id, &i.name, vaults::now_ms());
        vaults::set_member(r, &key, i.sync_role == "member");
    }) {
        eprintln!("could not remember the opened vault: {e}");
    }
}

/// The vault list with each vault's id read from its file header (it changes
/// when an invite gives a vault a new id).
fn with_file_ids(mut list: Vec<vaults::KnownVault>) -> Vec<vaults::KnownVault> {
    for v in &mut list {
        if let Ok(id) = Vault::peek_vault_id(&v.path) {
            v.vault_id = Some(id);
        }
    }
    list
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ vault commands

/// The vault list (without vaults removed from it), sorted by name.
#[tauri::command]
async fn list_vaults(app: AppHandle) -> CmdResult<Vec<vaults::KnownVault>> {
    let list = update_registry(&app, |r, dir| vaults::list(r, dir, false))?;
    blocking(move || with_file_ids(list)).await
}

/// The vault list for the switcher and Manage Vaults, including vaults removed
/// from the list, plus which one to offer first.
#[derive(Serialize)]
struct KnownVaults {
    vaults: Vec<vaults::KnownVault>,
    /// The vault to select first: the open one, else the last opened one.
    last_path: Option<String>,
    /// The vault open right now, if any.
    open_path: Option<String>,
    /// Where new vaults are created.
    folder: String,
}

#[tauri::command]
async fn known_vaults(app: AppHandle, state: State<'_, AppState>) -> CmdResult<KnownVaults> {
    let open_path = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| vaults::key(v.path()));
    let out = update_registry(&app, |r, dir| {
        let all = vaults::list(r, dir, true);
        KnownVaults {
            last_path: open_path.clone().or_else(|| vaults::preferred(r, &all)),
            open_path,
            folder: plain_path_string(dir),
            vaults: all,
        }
    })?;
    blocking(move || KnownVaults {
        vaults: with_file_ids(out.vaults),
        ..out
    })
    .await
}

/// One-time hand-over of the last-opened vault that rContact 1.0.5 kept in the
/// web view's storage. Returns the vault to select first.
#[tauri::command]
async fn adopt_legacy_last_vault(
    app: AppHandle,
    path: String,
    vault_id: Option<String>,
) -> CmdResult<Option<String>> {
    update_registry(&app, |r, dir| {
        let all = vaults::list(r, dir, true);
        vaults::adopt_legacy_last(r, &all, &path, vault_id.as_deref());
        vaults::preferred(r, &all)
    })
}

/// Add a `.vault` file from anywhere on disk to the vault list.
/// On a computer the file stays where it is. On iPhone / iPad use
/// [`import_vault_backup`], which copies the file into the app vault folder.
#[tauri::command]
async fn add_existing_vault(app: AppHandle, path: String) -> CmdResult<vaults::KnownVault> {
    if cfg!(mobile) {
        return import_vault_backup(app, path).await;
    }
    let p = Path::new(&path)
        .canonicalize()
        .map_err(|_| "Vault file not found".to_string())?;
    if p.extension().and_then(|e| e.to_str()) != Some("vault") || !p.is_file() {
        return Err("Please choose an rContact .vault file.".into());
    }
    let pp = p.clone();
    let id = blocking(move || Vault::peek_vault_id(&pp))
        .await?
        .map_err(|_| "That file is not an rContact vault.".to_string())?;
    let key = vaults::key(&p);
    let known = with_file_ids(update_registry(&app, |r, dir| vaults::list(r, dir, true))?);
    if let Some(dup) = known
        .iter()
        .find(|v| path_key(&v.path) != path_key(&key) && v.vault_id.as_deref() == Some(id.as_str()))
    {
        return Err(format!(
            "This is the same vault as \"{}\", which is already in the list ({}).",
            dup.label, dup.path
        ));
    }
    let list = update_registry(&app, |r, dir| {
        vaults::add_existing(r, dir, Path::new(&key), &id);
        vaults::list(r, dir, true)
    })?;
    list.into_iter()
        .find(|v| path_key(&v.path) == path_key(&key))
        .ok_or_else(|| "Could not add the vault.".to_string())
}

/// Rename a vault in the list. The open vault is renamed inside the vault (so
/// the new name syncs to your other devices); any other vault gets a name
/// shown on this device only. Returns the open vault's new info when it was
/// the one renamed.
#[tauri::command]
async fn rename_known_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    label: String,
) -> CmdResult<Option<VaultInfo>> {
    let label = label.trim().to_string();
    let renamed_open = {
        let mut g = state.vault.lock().await;
        match g.as_mut() {
            Some(v) if path_key(&vaults::key(v.path())) == path_key(&path) => {
                if label.is_empty() {
                    return Err("Please give the vault a name.".into());
                }
                v.set_vault_name(&label).map_err(friendly)?;
                Some(info(v)) // UI reloads vault_info after rename
            }
            _ => None,
        }
    };
    update_registry(&app, |r, _| {
        if renamed_open.is_some() {
            vaults::set_name(r, &path, &label)
        } else {
            vaults::set_label(r, &path, &label)
        }
    })?;
    Ok(renamed_open)
}

/// Remove a vault from the list. Never deletes the file: a file from elsewhere
/// is forgotten, a vault-folder file is hidden and can be shown again.
#[tauri::command]
async fn forget_vault(app: AppHandle, state: State<'_, AppState>, path: String) -> CmdResult<()> {
    let open = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| vaults::key(v.path()));
    if open.is_some_and(|o| path_key(&o) == path_key(&path)) {
        return Err("That vault is open — switch to another vault (or lock) first.".into());
    }
    update_registry(&app, |r, dir| vaults::remove(r, dir, &path))
}

/// Show a vault that was removed from the list again.
#[tauri::command]
async fn restore_vault(app: AppHandle, path: String) -> CmdResult<()> {
    update_registry(&app, |r, _| vaults::restore(r, &path))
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
    state.set_vault(v).await;
    after_password_unlock(&app, &state).await;
    let i = finish_unlock(&app, &state).await?;
    remember_open(&app, &i);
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
    state.set_vault(v).await;
    after_password_unlock(&app, &state).await;
    let i = finish_unlock(&app, &state).await?;
    remember_open(&app, &i);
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
    if state.vault.lock().await.is_none() {
        return Ok(None);
    }
    Ok(Some(session_info(&state).await?))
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
        return Err("This vault file is outside the rContact vault folder, so it was not deleted. Use Remove from List in Manage Vaults instead.".into());
    }
    let list_key = vaults::key(&vault_path);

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
    update_registry(&app, |r, _| vaults::forget_deleted(r, &list_key))?;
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
    state.touch();
    linked_session::combined_list(&state, &query, letter.as_deref()).await
}

/// The contact with its login passwords masked ([`redact::PASSWORD_MASK`]);
/// use `reveal_login_password` / `copy_login_password` for the real value.
#[tauri::command]
async fn get_contact(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<Contact> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| {
        v.get_contact(&id)
            .cloned()
            .map(|c| linked_session::stamp(redact::redacted(c), v.vault_id()))
            .ok_or_else(|| "Contact not found".to_string())
    })
    .await
}

/// Save a contact from the UI. Passwords that still hold the mask keep their
/// stored value (see [`rcontact_core::redact::restore_masked`]).
#[tauri::command]
async fn save_contact(state: State<'_, AppState>, contact: Contact) -> CmdResult<Contact> {
    state.touch();
    let owner = if contact.id.is_empty() {
        if contact.vault_id.is_empty() {
            state
                .vault
                .lock()
                .await
                .as_ref()
                .map(|v| v.vault_id().to_string())
                .ok_or("Vault is locked")?
        } else {
            linked_session::resolve_owner(&state, Some(&contact.vault_id), "").await?
        }
    } else {
        linked_session::resolve_owner(&state, Some(&contact.vault_id), &contact.id).await?
    };
    with_owner(&state, &owner, |v| {
        v.upsert_contact(contact)
            .map(|c| linked_session::stamp(redact::redacted(c), v.vault_id()))
            .map_err(friendly)
    })
    .await
}

/// The Delete button: moves the contact to Recently Deleted (restorable for
/// 30 days). Nothing is permanently removed by this command.
#[tauri::command]
async fn trash_contact(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<()> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| v.trash_contact(&id).map_err(friendly)).await
}

#[tauri::command]
async fn restore_contact(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<Contact> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| {
        v.restore_contact(&id)
            .map(|c| linked_session::stamp(redact::redacted(c), v.vault_id()))
            .map_err(friendly)
    })
    .await
}

#[tauri::command]
async fn list_trashed(state: State<'_, AppState>) -> CmdResult<Vec<ContactSummary>> {
    state.touch();
    linked_session::combined_trashed(&state).await
}

/// Permanently delete one contact that is in Recently Deleted.
#[tauri::command]
async fn purge_contact(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<()> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| v.purge_contact(&id).map_err(friendly)).await
}

/// Permanently delete everything in Recently Deleted; returns how many.
#[tauri::command]
async fn empty_trash(state: State<'_, AppState>) -> CmdResult<usize> {
    state.touch();
    let mut n = with_owner(
        &state,
        &state
            .vault
            .lock()
            .await
            .as_ref()
            .map(|v| v.vault_id().to_string())
            .ok_or("Vault is locked")?,
        |v| v.empty_trash().map_err(friendly),
    )
    .await?;
    let ids: Vec<String> = state.linked.lock().unwrap().keys().cloned().collect();
    for id in ids {
        n += with_owner(&state, &id, |v| v.empty_trash().map_err(friendly)).await?;
    }
    Ok(n)
}

#[tauri::command]
async fn scan_notes(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<NoteScan> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| v.scan_notes(&id).map_err(friendly)).await
}

#[tauri::command]
async fn extract_credential(
    state: State<'_, AppState>,
    id: String,
    suggestion: CredentialSuggestion,
    vault_id: Option<String>,
) -> CmdResult<Contact> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| {
        v.extract_credential(&id, &suggestion)
            .map(|c| linked_session::stamp(redact::redacted(c), v.vault_id()))
            .map_err(friendly)
    })
    .await
}

/// Replace passwords / PINs that are already saved as Logins but still sit
/// verbatim in the contact's notes with "[moved to Login: <label>]".
#[tauri::command]
async fn clean_moved_secrets(
    state: State<'_, AppState>,
    id: String,
    vault_id: Option<String>,
) -> CmdResult<Contact> {
    state.touch();
    let owner = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    with_owner(&state, &owner, |v| {
        v.clean_moved_secrets(&id)
            .map(|(c, _)| linked_session::stamp(redact::redacted(c), v.vault_id()))
            .map_err(friendly)
    })
    .await
}

/// Run `f` on the main vault or an unlocked linked vault.
async fn with_owner<T>(
    state: &AppState,
    vault_id: &str,
    f: impl FnOnce(&mut Vault) -> CmdResult<T>,
) -> CmdResult<T> {
    let main_id = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string())
        .ok_or("Vault is locked")?;
    if vault_id == main_id {
        let mut g = state.vault.lock().await;
        let v = g.as_mut().ok_or("Vault is locked")?;
        return f(v);
    }
    let mut linked = state.linked.lock().unwrap();
    let v = linked
        .get_mut(vault_id)
        .ok_or_else(|| "That linked vault is not unlocked.".to_string())?;
    f(v)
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
    let linked_ids: std::collections::HashSet<String> =
        state.linked.lock().unwrap().keys().cloned().collect();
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
            needs_password: !linked_ids.contains(&id) && !keys.contains_key(&id),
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
    vault_id: Option<String>,
) -> CmdResult<TransferView> {
    state.touch();
    let source_id = linked_session::resolve_owner(&state, vault_id.as_deref(), &id).await?;
    let p = checked_vault_path(&app, &target_path)?;
    let target_id = Vault::peek_vault_id(&p).map_err(friendly)?;
    let main_id = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string())
        .ok_or("Vault is locked")?;

    // Prefer an already-unlocked vault (main or linked) so we never open the
    // same SQLite file twice.
    if target_id == main_id || state.linked.lock().unwrap().contains_key(&target_id) {
        return transfer_between_open(
            &state,
            &source_id,
            &target_id,
            &id,
            include_notes,
            include_logins,
            keep_copy,
        )
        .await;
    }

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
        .insert(target_id.clone(), target.export_data_key());
    let out = if source_id == main_id {
        let mut g = state.vault.lock().await;
        let v = g.as_mut().ok_or("Vault is locked")?;
        v.transfer_contact_to(&id, &mut target, include_notes, include_logins, keep_copy)
            .map_err(friendly)?
    } else {
        let mut linked = state.linked.lock().unwrap();
        let v = linked
            .get_mut(&source_id)
            .ok_or("That linked vault is not unlocked.")?;
        v.transfer_contact_to(&id, &mut target, include_notes, include_logins, keep_copy)
            .map_err(friendly)?
    };
    Ok(TransferView {
        source: out
            .source
            .map(|c| linked_session::stamp(redact::redacted(c), &source_id)),
        target_vault_name: out.target_vault_name,
        moved: !keep_copy,
        source_removed: out.source_removed,
    })
}

async fn transfer_between_open(
    state: &AppState,
    source_id: &str,
    target_id: &str,
    contact_id: &str,
    include_notes: bool,
    include_logins: bool,
    keep_copy: bool,
) -> CmdResult<TransferView> {
    if source_id == target_id {
        return Err("choose a different vault to move into".into());
    }
    let main_id = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string())
        .ok_or("Vault is locked")?;

    // Lock main + linked together by taking the target out, transferring, putting back.
    if source_id == main_id {
        let mut target = if target_id == main_id {
            return Err("choose a different vault to move into".into());
        } else {
            state
                .linked
                .lock()
                .unwrap()
                .remove(target_id)
                .ok_or("That linked vault is not unlocked.")?
        };
        let result = {
            let mut g = state.vault.lock().await;
            let v = g.as_mut().ok_or("Vault is locked")?;
            v.transfer_contact_to(
                contact_id,
                &mut target,
                include_notes,
                include_logins,
                keep_copy,
            )
            .map_err(friendly)
        };
        state
            .linked
            .lock()
            .unwrap()
            .insert(target_id.to_string(), target);
        let out = result?;
        return Ok(TransferView {
            source: out
                .source
                .map(|c| linked_session::stamp(redact::redacted(c), source_id)),
            target_vault_name: out.target_vault_name,
            moved: !keep_copy,
            source_removed: out.source_removed,
        });
    }

    // Source is a linked vault.
    let mut source = state
        .linked
        .lock()
        .unwrap()
        .remove(source_id)
        .ok_or("That linked vault is not unlocked.")?;
    let result = if target_id == main_id {
        let mut g = state.vault.lock().await;
        let target = g.as_mut().ok_or("Vault is locked")?;
        source
            .transfer_contact_to(contact_id, target, include_notes, include_logins, keep_copy)
            .map_err(friendly)
    } else {
        let mut target = state
            .linked
            .lock()
            .unwrap()
            .remove(target_id)
            .ok_or("That linked vault is not unlocked.")?;
        let r = source
            .transfer_contact_to(
                contact_id,
                &mut target,
                include_notes,
                include_logins,
                keep_copy,
            )
            .map_err(friendly);
        state
            .linked
            .lock()
            .unwrap()
            .insert(target_id.to_string(), target);
        r
    };
    state
        .linked
        .lock()
        .unwrap()
        .insert(source_id.to_string(), source);
    let out = result?;
    Ok(TransferView {
        source: out
            .source
            .map(|c| linked_session::stamp(redact::redacted(c), source_id)),
        target_vault_name: out.target_vault_name,
        moved: !keep_copy,
        source_removed: out.source_removed,
    })
}

// ------------------------------------------------------------------ backup

fn backup_write_error(e: rcontact_core::Error) -> String {
    match e {
        rcontact_core::Error::AlreadyExists(_) => {
            "A file with that name already exists — choose another name.".to_string()
        }
        other => friendly(other),
    }
}

/// Write a backup, replacing an empty placeholder the iOS save picker created.
fn write_backup_file(v: &Vault, dest: &Path) -> CmdResult<()> {
    if dest.exists() {
        let tmp = dest.with_file_name(format!(
            "{}.rcontact-backup-out",
            dest.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("backup")
        ));
        let _ = std::fs::remove_file(&tmp);
        v.backup_to(&tmp).map_err(backup_write_error)?;
        mobile_files::copy_replacing(&tmp, dest)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(())
    } else {
        v.backup_to(dest).map_err(backup_write_error)
    }
}

fn export_staging_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    let dir = app
        .path()
        .document_dir()
        .or_else(|_| app.path().app_cache_dir())
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(match dir.canonicalize() {
        Ok(c) => PathBuf::from(plain_path_string(&c)),
        Err(_) => dir,
    })
}

/// Save a consistent, still-encrypted copy of the open vault to `dest_path`
/// (chosen by the user in a save dialog).
#[tauri::command]
async fn export_vault_backup(state: State<'_, AppState>, dest_path: String) -> CmdResult<()> {
    let dest = mobile_files::dialog_fs_path(&dest_path)?;
    if dest.as_os_str().is_empty() {
        return Err("Please choose where to save the backup.".into());
    }
    with_vault!(state, v => write_backup_file(v, &dest))
}

/// iPhone / iPad: write the export into Documents first so the Files picker
/// copies a real backup (the picker otherwise creates an empty placeholder).
/// `kind` is `backup`, `json`, `csv` or `vcard`.
#[tauri::command]
async fn stage_export_file(
    app: AppHandle,
    state: State<'_, AppState>,
    suggested_name: String,
    kind: String,
) -> CmdResult<String> {
    let fallback_ext = match kind.as_str() {
        "backup" => "vault",
        "json" => "json",
        "csv" => "csv",
        "vcard" => "vcf",
        _ => return Err("Unknown export type.".into()),
    };
    let name = mobile_files::safe_export_name(&suggested_name, fallback_ext);
    let dir = export_staging_dir(&app)?;
    let dest = dir.join(&name);
    if dest.exists() {
        std::fs::remove_file(&dest)
            .map_err(|e| format!("Could not replace the previous export: {e}"))?;
    }
    if kind == "backup" {
        with_vault!(state, v => v.backup_to(&dest).map_err(backup_write_error))?;
    } else {
        sharing::write_contacts_export(&state, &dest, &kind).await?;
    }
    Ok(plain_path_string(&dest))
}

/// Finish a staged mobile export: copy into the picker destination if needed,
/// then delete the Documents staging file. `dest_path` is null when cancelled.
#[tauri::command]
async fn finish_export_file(
    app: AppHandle,
    staged_path: String,
    dest_path: Option<String>,
) -> CmdResult<()> {
    let staged = mobile_files::dialog_fs_path(&staged_path)?;
    let dir = export_staging_dir(&app)?;
    let staged_canon = staged.canonicalize().unwrap_or(staged.clone());
    if !mobile_files::is_direct_child(&dir, &staged_canon)
        && !mobile_files::is_direct_child(&dir, &staged)
    {
        return Err("The export file is not in the staging folder.".into());
    }
    let result = if let Some(dest_raw) = dest_path.filter(|s| !s.trim().is_empty()) {
        let dest = mobile_files::dialog_fs_path(&dest_raw)?;
        mobile_files::publish_staged(&staged, &dest)
    } else {
        Ok(())
    };
    let _ = std::fs::remove_file(&staged);
    result
}

/// Copy a `.vault` backup into this device's vault folder and add it to the list.
/// Used to restore an encrypted backup on iPhone / iPad (and as a copy-in on desktop).
#[tauri::command]
async fn import_vault_backup(app: AppHandle, path: String) -> CmdResult<vaults::KnownVault> {
    let src = mobile_files::dialog_fs_path(&path)?;
    let src = src
        .canonicalize()
        .map_err(|_| "Vault file not found".to_string())?;
    if !src.is_file() {
        return Err("Please choose an rContact .vault file.".into());
    }
    let peek = src.clone();
    let id = blocking(move || Vault::peek_vault_id(&peek))
        .await?
        .map_err(|_| "That file is not an rContact vault.".to_string())?;
    let known = with_file_ids(update_registry(&app, |r, dir| vaults::list(r, dir, true))?);
    if let Some(dup) = known
        .iter()
        .find(|v| v.vault_id.as_deref() == Some(id.as_str()))
    {
        return Err(format!(
            "This is the same vault as \"{}\", which is already on this device.",
            dup.label
        ));
    }
    let dir = vault_dir(&app)?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Restored");
    let dest = new_vault_path(&dir, stem);
    std::fs::copy(&src, &dest).map_err(|e| format!("Could not copy the backup: {e}"))?;
    let key = vaults::key(&dest);
    let list = update_registry(&app, |r, dir| {
        vaults::add_existing(r, dir, Path::new(&key), &id);
        vaults::list(r, dir, true)
    })?;
    with_file_ids(list)
        .into_iter()
        .find(|v| path_key(&v.path) == path_key(&key))
        .ok_or_else(|| "Could not add the restored vault.".to_string())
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
    state.set_vault(v).await;
    let i = finish_unlock(&app, &state).await?;
    remember_open(&app, &i);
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
    let key = check_app_pin(&dir, &id, pin).await?;
    state.lock_all().await;
    let v = blocking(move || open_with_stored_key(&p, &key)).await??;
    state.set_vault(v).await;
    let i = finish_unlock(&app, &state).await?;
    remember_open(&app, &i);
    Ok(i)
}

/// Unwrap the stored PIN bundle with `pin`. Wrong PINs are counted; too many
/// delete the PIN (the master password is needed again).
async fn check_app_pin(
    dir: &Path,
    vault_id: &str,
    pin: Zeroizing<String>,
) -> CmdResult<Zeroizing<Vec<u8>>> {
    let id2 = vault_id.to_string();
    let key = blocking(move || -> CmdResult<_> {
        let bundle = quick_unlock::load_pin_bundle(&id2)?;
        quick_unlock::unwrap_with_pin(&id2, &pin, &bundle)
    })
    .await??;
    let Some(key) = key else {
        let used = quick_unlock::record_pin_failure(dir, vault_id)?;
        if used >= quick_unlock::PIN_MAX_ATTEMPTS {
            quick_unlock::set_pin_marker(dir, vault_id, false)?;
            quick_unlock::delete_pin(vault_id)?;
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
    quick_unlock::reset_pin_failures(dir, vault_id)?;
    Ok(key)
}

// ------------------------------------------------------------------ lock settings

/// Lock settings of the open vault on this device.
#[tauri::command]
async fn get_lock_settings(state: State<'_, AppState>) -> CmdResult<LockSettings> {
    with_vault!(state, v => v.lock_settings().map_err(friendly))
}

/// Change the lock settings (Settings → Security). Takes effect immediately.
#[tauri::command]
async fn set_lock_settings(
    state: State<'_, AppState>,
    settings: LockSettings,
) -> CmdResult<LockSettings> {
    let stored = with_vault!(state, v => v.set_lock_settings(&settings).map_err(friendly))?;
    state.apply_lock_settings(&stored);
    Ok(stored)
}

// ------------------------------------------------------------------ login password access

/// The Touch ID / Face ID label when this device can show an interactive
/// biometric / device-owner prompt. A Mac that can only ask for its login
/// password doesn't count, and Windows / Linux Quick Unlock never prompts, so
/// those fall back to the app PIN or the master password.
#[cfg(mobile)]
fn interactive_biometric_label(app: &AppHandle) -> Option<String> {
    device_auth_label(app)
}

#[cfg(target_os = "macos")]
fn interactive_biometric_label(app: &AppHandle) -> Option<String> {
    device_auth_label(app).filter(|l| l == "Touch ID" || l == "Apple Watch")
}

#[cfg(not(any(mobile, target_os = "macos")))]
fn interactive_biometric_label(_app: &AppHandle) -> Option<String> {
    None
}

/// How password access is confirmed for the open vault on this device, the
/// prompt's name (biometric mode) and the vault id.
async fn secret_auth_mode(
    app: &AppHandle,
    state: &AppState,
) -> CmdResult<(SecretAuthMode, Option<String>, String)> {
    let id = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| v.vault_id().to_string())
        .ok_or("Vault is locked")?;
    let a = app.clone();
    if let Some(label) = blocking(move || interactive_biometric_label(&a)).await? {
        return Ok((SecretAuthMode::Biometric, Some(label), id));
    }
    let mode = if quick_unlock::pin_enabled(&app_data(app)?, &id) {
        SecretAuthMode::Pin
    } else {
        SecretAuthMode::Password
    };
    Ok((mode, None, id))
}

/// The master password was just typed to open the vault: on devices without
/// fast unlock, login passwords stay available for the configured window.
async fn after_password_unlock(app: &AppHandle, state: &AppState) {
    if let Ok((mode, _, _)) = secret_auth_mode(app, state).await {
        grant_after_password_unlock(state, mode, Instant::now());
    }
}

fn grant_after_password_unlock(state: &AppState, mode: SecretAuthMode, now: Instant) {
    if mode == SecretAuthMode::Password {
        let minutes = state.secret_unlock_minutes.load(Ordering::Relaxed);
        state.with_secret_auth(|a| a.grant_window(now, minutes));
    }
}

/// The stored password (or previous password) of a login, only when access
/// has been confirmed for `login_id`. Checked before the vault is read.
async fn gated_login_password(
    state: &AppState,
    mode: SecretAuthMode,
    contact_id: &str,
    login_id: &str,
    history_index: Option<usize>,
    vault_id: Option<&str>,
) -> CmdResult<Zeroizing<String>> {
    if !state.with_secret_auth(|a| a.allow(login_id, mode.fast(), Instant::now())) {
        return Err(SECRET_AUTH_REQUIRED.into());
    }
    let owner = linked_session::resolve_owner(state, vault_id, contact_id).await?;
    with_owner(state, &owner, |v| {
        let c = v
            .get_contact(contact_id)
            .ok_or_else(|| "Contact not found".to_string())?;
        redact::login_password(c, login_id, history_index)
            .map(|p| Zeroizing::new(p.to_string()))
            .ok_or_else(|| "Login not found — please save the contact first.".to_string())
    })
    .await
}

/// Explicit **Show**: the only path that sends a stored login password to the
/// UI. Fails with `SECRET_AUTH_REQUIRED` until `authorize_secret_access`.
#[tauri::command]
async fn reveal_login_password(
    app: AppHandle,
    state: State<'_, AppState>,
    contact_id: String,
    login_id: String,
    history_index: Option<usize>,
    vault_id: Option<String>,
) -> CmdResult<String> {
    let (mode, _, _) = secret_auth_mode(&app, &state).await?;
    let pw = gated_login_password(
        &state,
        mode,
        &contact_id,
        &login_id,
        history_index,
        vault_id.as_deref(),
    )
    .await?;
    Ok(pw.to_string())
}

/// **Copy**: puts a stored login password on the clipboard entirely on the
/// Rust side (auto-cleared like other secrets). Same gate as Show.
#[tauri::command]
async fn copy_login_password(
    app: AppHandle,
    state: State<'_, AppState>,
    contact_id: String,
    login_id: String,
    history_index: Option<usize>,
    clear_after_secs: u64,
    vault_id: Option<String>,
) -> CmdResult<()> {
    let (mode, _, _) = secret_auth_mode(&app, &state).await?;
    let pw = gated_login_password(
        &state,
        mode,
        &contact_id,
        &login_id,
        history_index,
        vault_id.as_deref(),
    )
    .await?;
    if pw.is_empty() {
        return Err("This login has no password saved.".into());
    }
    put_secret_on_clipboard(&app, &state, pw, clear_after_secs)
}

#[derive(Serialize)]
struct SecretAuthStatus {
    mode: SecretAuthMode,
    fast_unlock_available: bool,
    /// Seconds left in the master-password window (password mode only).
    unlocked_remaining_secs: Option<u64>,
    secret_unlock_minutes: u32,
    /// "Face ID", "Touch ID", "Apple Watch" or "Passcode" in biometric mode.
    label: Option<String>,
}

fn secret_auth_status_for(
    state: &AppState,
    mode: SecretAuthMode,
    label: Option<String>,
) -> SecretAuthStatus {
    let remaining = if mode.fast() {
        None
    } else {
        state
            .with_secret_auth(|a| a.remaining(Instant::now()))
            .map(|d| d.as_secs().max(1))
    };
    SecretAuthStatus {
        mode,
        fast_unlock_available: mode.fast(),
        unlocked_remaining_secs: remaining,
        secret_unlock_minutes: state.secret_unlock_minutes.load(Ordering::Relaxed),
        label,
    }
}

#[tauri::command]
async fn get_secret_auth_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<SecretAuthStatus> {
    let (mode, label, _) = secret_auth_mode(&app, &state).await?;
    Ok(secret_auth_status_for(&state, mode, label))
}

/// Confirm access before Show / Copy of login `id`'s password.
///
/// * Biometric mode, no password: shows the Face ID / Touch ID prompt.
/// * PIN mode: checks `pin` (wrong PINs count towards turning the PIN off).
/// * Any mode with `password`: checks the master password. In password mode
///   this opens the `secret_unlock_minutes` window; otherwise it allows this
///   one access (a fallback when the prompt or PIN can't be used).
///
/// Fast modes grant a one-shot permit for `id`, valid for 15 s.
#[tauri::command]
async fn authorize_secret_access(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    action: Option<String>,
    password: Option<String>,
    pin: Option<String>,
) -> CmdResult<SecretAuthStatus> {
    if id.trim().is_empty() {
        return Err("Login not found — please save the contact first.".into());
    }
    let (mode, label, vault_id) = secret_auth_mode(&app, &state).await?;
    if let Some(password) = password.filter(|p| !p.is_empty()).map(Zeroizing::new) {
        with_vault!(state, v => v.key_bundle().unlock(&password).map(|_| ()).map_err(friendly))?;
        let minutes = state.secret_unlock_minutes.load(Ordering::Relaxed);
        state.with_secret_auth(|a| {
            if mode.fast() {
                a.grant_permit(&id, Instant::now());
            } else {
                a.grant_window(Instant::now(), minutes);
            }
        });
    } else {
        match mode {
            SecretAuthMode::Biometric => {
                let reason = match action.as_deref() {
                    Some("copy") => "Copy a saved password from rContact",
                    _ => "Show a saved password in rContact",
                };
                device_auth(&app, reason).await?;
            }
            SecretAuthMode::Pin => {
                let pin = Zeroizing::new(pin.unwrap_or_default());
                if pin.is_empty() {
                    return Err("Please enter your PIN.".into());
                }
                check_app_pin(&app_data(&app)?, &vault_id, pin).await?;
            }
            SecretAuthMode::Password => {
                return Err("Please enter your master password.".into());
            }
        }
        state.with_secret_auth(|a| a.grant_permit(&id, Instant::now()));
    }
    state.touch();
    Ok(secret_auth_status_for(&state, mode, label))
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
    state.set_vault(v).await;
    after_password_unlock(&app, &state).await;
    let vault = finish_unlock(&app, &state).await?;
    remember_open(&app, &vault);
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
async fn sync_now(app: AppHandle, state: State<'_, AppState>) -> CmdResult<SyncReport> {
    let _running = state.live.begin_manual();
    let report = match linked_session::sync_main_and_linked(&state, true).await {
        Ok(r) => r,
        Err(e) => return Err(remote_wipe::map_sync_error(&app, e).await),
    };
    linked_session::refresh_linked_after_sync(&app, &state).await?;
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
        return Err("This vault is already on this device — pick it from the vault list and unlock it. (If you removed it from the list, use Manage Vaults → Show Again. To change its sync settings, use Settings → Sync.)".into());
    }
    let path = new_vault_path(&dir, name);
    state.lock_all().await;
    match sync::join_vault(&path, vault_id, &password, &cfg).await {
        Ok((v, _report)) => {
            state.set_vault(v).await;
            after_password_unlock(app, state).await;
            let i = finish_unlock(app, state).await?;
            remember_open(app, &i);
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
            if !same_path(&other, &current) {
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

// ------------------------------------------------------------------ linked shared vaults

#[derive(Serialize)]
struct LinkTarget {
    vault_id: String,
    path: String,
    label: String,
}

/// Other vaults on this device that can be linked into the open vault.
#[tauri::command]
async fn link_targets(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Vec<LinkTarget>> {
    let current = state
        .vault
        .lock()
        .await
        .as_ref()
        .map(|v| (v.vault_id().to_string(), v.links()))
        .ok_or("Vault is locked")?;
    let already: std::collections::HashSet<String> = current
        .1
        .iter()
        .map(|l| l.target_vault_id.clone())
        .collect();
    let mut out = Vec::new();
    for f in list_vaults(app).await? {
        let Ok(id) = Vault::peek_vault_id(&f.path) else {
            continue;
        };
        if id == current.0 || already.contains(&id) {
            continue;
        }
        out.push(LinkTarget {
            vault_id: id,
            path: f.path,
            label: f.label,
        });
    }
    Ok(out)
}

/// Link another vault: verify its master password, wrap its data key, store
/// the link in the open vault, and keep the linked vault unlocked.
#[tauri::command]
async fn link_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    password: String,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    let p = checked_vault_path(&app, &path)?;
    let files = linked_session::vault_files(&app)?;
    let opened = {
        let mut g = state.vault.lock().await;
        let main = g.as_mut().ok_or("Vault is locked")?;
        rcontact_core::links::link_vault(main, &p, &password, &files).map_err(friendly)?
    };
    state
        .linked
        .lock()
        .unwrap()
        .insert(opened.vault_id().to_string(), opened);
    linked_session::unlock_linked_for_open_vault(&app, &state).await?;
    live_sync::restart(&app).await;
    session_info(&state).await
}

/// Stop showing a linked vault inline. Neither vault nor any contact is deleted.
#[tauri::command]
async fn unlink_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
) -> CmdResult<VaultInfo> {
    {
        let mut g = state.vault.lock().await;
        let main = g.as_mut().ok_or("Vault is locked")?;
        main.remove_link(&vault_id).map_err(friendly)?;
    }
    state.linked.lock().unwrap().remove(&vault_id);
    state
        .link_notices
        .lock()
        .unwrap()
        .retain(|n| n.target_vault_id != vault_id);
    live_sync::restart(&app).await;
    session_info(&state).await
}

/// Re-enter a linked vault's master password after auto-unlock failed.
#[tauri::command]
async fn relink_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_id: String,
    password: String,
) -> CmdResult<VaultInfo> {
    let password = Zeroizing::new(password);
    let files = linked_session::vault_files(&app)?;
    let path = files
        .get(&vault_id)
        .cloned()
        .ok_or("That vault is not on this device. Add it first, then try again.")?;
    let opened = {
        let mut g = state.vault.lock().await;
        let main = g.as_mut().ok_or("Vault is locked")?;
        rcontact_core::links::relink_vault(main, &path, &password, &files).map_err(friendly)?
    };
    state
        .linked
        .lock()
        .unwrap()
        .insert(opened.vault_id().to_string(), opened);
    linked_session::unlock_linked_for_open_vault(&app, &state).await?;
    live_sync::restart(&app).await;
    session_info(&state).await
}

/// Which kind of build this is, so the UI can hide desktop-only features
/// (importing .MDB files, auto-update). Encrypted backup export works on
/// iPhone and iPad through the Files picker.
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

/// Linux: WebKitGTK has spell checking disabled by default and neither Tauri nor
/// wry turns it on, so misspelled words are never marked and the right-click menu
/// offers no suggestions. Turn it on for the languages the enchant dictionaries
/// can check (the user's locale first), so the editor's `spellcheck="true"` works.
#[cfg(target_os = "linux")]
fn enable_spell_checking(app: &tauri::AppHandle) {
    use tauri::Manager;
    use webkit2gtk::{WebContextExt, WebViewExt};
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.with_webview(|webview| {
        let Some(context) = webview.inner().context() else {
            return;
        };
        let available: Vec<String> = enchant_dictionaries();
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .map(|v| v.split(['.', '@']).next().unwrap_or("").replace('-', "_"))
            .find(|v| !v.is_empty() && v != "C" && v != "POSIX");
        let mut languages: Vec<String> = Vec::new();
        if let Some(loc) = &locale {
            // Prefer the locale's own dictionary, else any dictionary for its language.
            if available.contains(loc) {
                languages.push(loc.clone());
            } else if let Some(lang) = loc.split('_').next() {
                languages.extend(
                    available
                        .iter()
                        .filter(|d| d.split('_').next() == Some(lang))
                        .cloned(),
                );
            }
        }
        if languages.is_empty() {
            languages = available;
        }
        if languages.is_empty() {
            // No dictionary found: still enable, with the locale (or en_US) as a hint.
            languages.push(locale.unwrap_or_else(|| "en_US".to_string()));
        }
        let refs: Vec<&str> = languages.iter().map(String::as_str).collect();
        context.set_spell_checking_languages(&refs);
        context.set_spell_checking_enabled(true);
    });
}

/// Dictionary names (`en_AU`, `de_DE`, …) installed for enchant, which WebKitGTK uses.
#[cfg(target_os = "linux")]
fn enchant_dictionaries() -> Vec<String> {
    let mut dirs: Vec<std::path::PathBuf> = vec![
        "/usr/share/hunspell".into(),
        "/usr/share/myspell/dicts".into(),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::Path::new(&home).join(".local/share/hunspell"));
    }
    let mut out: Vec<String> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(dict) = name.strip_suffix(".dic") {
                if !out.iter().any(|d| d == dict) {
                    out.push(dict.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Single instance (desktop): must be the first plugin registered. Starting
    // the app again while the window is hidden brings the existing window back.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        desktop_shell::show_main_window(app);
    }));
    let builder = builder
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
    // Close hides the window on desktop. Windows and Linux also get a tray
    // icon; macOS uses the Dock instead. Mobile builds skip this so they still compile.
    #[cfg(desktop)]
    let builder = builder
        .menu(desktop_shell::app_menu)
        .on_menu_event(desktop_shell::on_menu_event)
        .on_window_event(desktop_shell::on_window_event);
    builder
        .manage(AppState::default())
        .setup(|app| {
            spawn_auto_lock(app.handle().clone());
            #[cfg(all(desktop, not(target_os = "macos")))]
            desktop_shell::setup_tray(app.handle())?;
            #[cfg(target_os = "linux")]
            enable_spell_checking(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_vaults,
            known_vaults,
            adopt_legacy_last_vault,
            add_existing_vault,
            rename_known_vault,
            forget_vault,
            restore_vault,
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
            clean_moved_secrets,
            generate_password,
            generate_password_with,
            totp_code,
            share_targets,
            share_contact,
            link_targets,
            link_vault,
            unlink_vault,
            relink_vault,
            export_vault_backup,
            stage_export_file,
            finish_export_file,
            import_vault_backup,
            quick_unlock_status,
            set_quick_unlock,
            quick_unlock_vault,
            set_unlock_pin,
            pin_unlock_vault,
            copy_secret,
            get_lock_settings,
            set_lock_settings,
            get_secret_auth_status,
            authorize_secret_access,
            reveal_login_password,
            copy_login_password,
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
            address_lookup::lookup_address,
            sharing::get_creator_config,
            sharing::set_creator_config,
            sharing::clear_creator_token,
            sharing::create_shared_vault,
            sharing::join_shared_vault,
            sharing::list_sharing,
            sharing::mint_member_invite,
            sharing::revoke_member_invite,
            sharing::revoke_member_token,
            sharing::wipe_shared_vault,
            sharing::export_contacts_file,
        ])
        .build(tauri::generate_context!())
        .expect("error while running rContact")
        .run(|app_handle, event| {
            #[cfg(desktop)]
            desktop_shell::on_run_event(app_handle, &event);
            #[cfg(not(desktop))]
            {
                let _ = (app_handle, event);
            }
        });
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

    use rcontact_core::crypto::KdfParams;
    use rcontact_core::CredentialEntry;

    /// Back-date the last activity; `false` when the machine has been up for
    /// less than `ago` (an `Instant` can't go back before boot).
    fn idle_since(s: &AppState, ago: Duration) -> bool {
        match Instant::now().checked_sub(ago) {
            Some(t) => {
                *s.last_activity.lock().unwrap() = t;
                true
            }
            None => false,
        }
    }

    fn idle_settings(minutes: u32) -> LockSettings {
        LockSettings {
            lock_mode: LockMode::Idle,
            auto_lock_minutes: minutes,
            secret_unlock_minutes: 30,
        }
    }

    #[test]
    fn backend_auto_lock_threshold() {
        let s = AppState::default();
        // Default idle timeout is 10 minutes; the backstop is one minute later.
        assert_eq!(s.backend_limit(), Duration::from_secs(11 * 60));
        assert!(!idle_expired(
            Duration::from_secs(10 * 60),
            s.backend_limit()
        ));
        assert!(idle_expired(s.backend_limit(), s.backend_limit()));
        assert!(idle_expired(Duration::MAX, s.backend_limit()));
        s.apply_lock_settings(&idle_settings(5));
        assert_eq!(s.backend_limit(), Duration::from_secs(6 * 60));
        // Out-of-range minutes are clamped to 1..=240.
        s.apply_lock_settings(&idle_settings(0));
        assert_eq!(s.backend_limit(), Duration::from_secs(2 * 60));
        s.apply_lock_settings(&idle_settings(10_000));
        assert_eq!(s.backend_limit(), Duration::from_secs(241 * 60));
    }

    #[test]
    fn activity_resets_idle_timer() {
        let s = AppState::default();
        s.apply_lock_settings(&idle_settings(10));
        if !idle_since(&s, Duration::from_secs(3600)) {
            return;
        }
        assert!(idle_expired(s.idle_for(), s.backend_limit()));
        s.touch();
        assert!(!idle_expired(s.idle_for(), s.backend_limit()));
    }

    #[test]
    fn daily_mode_locks_on_a_new_day_not_when_idle() {
        let s = AppState::default();
        assert!(s.lock_daily.load(Ordering::Relaxed), "daily is the default");
        assert_eq!(s.lock_due((2026, 12, 12)), None, "nothing unlocked yet");
        *s.unlocked_on.lock().unwrap() = Some((2026, 12, 12));
        let backdated = idle_since(&s, Duration::from_secs(5 * 3600));
        assert_eq!(
            s.lock_due((2026, 12, 12)),
            None,
            "same day: idle never locks"
        );
        assert_eq!(s.lock_due((2026, 12, 13)), Some("new-day"), "past midnight");
        assert_eq!(
            s.lock_due((2027, 1, 4)),
            Some("new-day"),
            "next working day"
        );
        assert_eq!(
            s.lock_due((2026, 12, 11)),
            Some("new-day"),
            "clock moved back"
        );
        // Idle mode uses the timer instead (and ignores the date).
        s.apply_lock_settings(&idle_settings(5));
        if backdated {
            assert_eq!(s.lock_due((2026, 12, 12)), Some("idle"));
        }
        s.touch();
        assert_eq!(s.lock_due((2026, 12, 13)), None);
        // Back to daily.
        s.apply_lock_settings(&LockSettings::default());
        assert_eq!(s.lock_due((2026, 12, 13)), Some("new-day"));
    }

    #[test]
    fn idle_mode_locks_only_after_the_timeout_plus_grace() {
        let s = AppState::default();
        s.apply_lock_settings(&idle_settings(1));
        *s.unlocked_on.lock().unwrap() = Some((2026, 12, 12));
        s.touch();
        assert_eq!(s.lock_due((2026, 12, 12)), None);
        if idle_since(&s, Duration::from_secs(90)) {
            assert_eq!(s.lock_due((2026, 12, 12)), None, "inside the 60 s grace");
        }
        if idle_since(&s, Duration::from_secs(121)) {
            assert_eq!(s.lock_due((2026, 12, 12)), Some("idle"));
        }
    }

    #[test]
    fn local_day_uses_the_calendar_date() {
        use chrono::TimeZone as _;
        let t = chrono::Local
            .with_ymd_and_hms(2026, 12, 31, 23, 59, 30)
            .unwrap();
        assert_eq!(local_day_at(t), (2026, 12, 31));
        assert_eq!(
            local_day_at(t + chrono::Duration::seconds(31)),
            (2027, 1, 1)
        );
    }

    #[test]
    fn fast_unlock_permit_is_single_use_and_per_login() {
        let mut a = SecretAuth::default();
        let now = Instant::now();
        assert!(!a.allow("x", true, now), "nothing granted");
        a.grant_permit("x", now);
        assert!(!a.allow("y", true, now), "permit is for one login only");
        assert!(a.allow("x", true, now));
        assert!(!a.allow("x", true, now), "used up");
        a.grant_permit("x", now);
        assert!(!a.allow("x", true, now + SECRET_PERMIT_TTL), "expired");
        // A master-password window never counts while fast unlock exists.
        a.grant_window(now, 30);
        assert!(!a.allow("x", true, now));
    }

    #[test]
    fn master_password_window_grants_and_expires() {
        let mut a = SecretAuth::default();
        let now = Instant::now();
        assert!(!a.allow("id", false, now));
        a.grant_window(now, 30);
        assert!(a.allow("id", false, now));
        assert!(
            a.allow("other", false, now),
            "any login while the window is open"
        );
        assert!(
            a.allow("id", false, now + Duration::from_secs(29 * 60)),
            "reusable"
        );
        assert!(
            !a.allow("id", false, now + Duration::from_secs(30 * 60)),
            "expired"
        );
        assert_eq!(a.remaining(now + Duration::from_secs(31 * 60)), None);
        assert_eq!(
            a.remaining(now + Duration::from_secs(60)),
            Some(Duration::from_secs(29 * 60))
        );
        a.grant_window(now, 10_000);
        assert!(
            a.allow("id", false, now + Duration::from_secs(239 * 60)),
            "clamped to 240"
        );
        assert!(!a.allow("id", false, now + Duration::from_secs(240 * 60)));
    }

    /// An app state with an open vault holding one contact with one login.
    fn open_state(dir: &tempfile::TempDir) -> (AppState, String, String) {
        let p = dir.path().join("t.vault");
        let mut v =
            Vault::create_with_kdf(&p, "T", "correct horse", KdfParams::insecure_for_tests())
                .unwrap();
        let mut c = Contact::new();
        c.first_name = "Sample".into();
        c.credentials.push(CredentialEntry::new(
            "Shop",
            "https://shop.example",
            "buyer",
            "Stored-Pass-1",
        ));
        let c = v.upsert_contact(c).unwrap();
        let mut changed = c.clone();
        changed.credentials[0].password = "Stored-Pass-2".into();
        let c = v.upsert_contact(changed).unwrap();
        let s = AppState::default();
        tauri::async_runtime::block_on(s.set_vault(v));
        (s, c.id.clone(), c.credentials[0].id.clone())
    }

    fn reveal(
        s: &AppState,
        mode: SecretAuthMode,
        cid: &str,
        lid: &str,
        idx: Option<usize>,
    ) -> CmdResult<String> {
        tauri::async_runtime::block_on(gated_login_password(s, mode, cid, lid, idx, None))
            .map(|p| p.to_string())
    }

    #[test]
    fn contacts_sent_to_the_ui_never_hold_login_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let (s, cid, _) = open_state(&dir);
        let c = tauri::async_runtime::block_on(async {
            let g = s.vault.lock().await;
            redact::redacted(g.as_ref().unwrap().get_contact(&cid).unwrap().clone())
        });
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("Stored-Pass"), "{json}");
        assert_eq!(c.credentials[0].password, redact::PASSWORD_MASK);
    }

    #[test]
    fn login_password_reveal_needs_a_fresh_confirmation_with_fast_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let (s, cid, lid) = open_state(&dir);
        for mode in [SecretAuthMode::Biometric, SecretAuthMode::Pin] {
            assert_eq!(
                reveal(&s, mode, &cid, &lid, None).unwrap_err(),
                SECRET_AUTH_REQUIRED
            );
            s.with_secret_auth(|a| a.grant_permit(&lid, Instant::now()));
            assert_eq!(reveal(&s, mode, &cid, &lid, None).unwrap(), "Stored-Pass-2");
            assert_eq!(
                reveal(&s, mode, &cid, &lid, None).unwrap_err(),
                SECRET_AUTH_REQUIRED,
                "a permit is single-use"
            );
            // History needs the same confirmation.
            assert_eq!(
                reveal(&s, mode, &cid, &lid, Some(0)).unwrap_err(),
                SECRET_AUTH_REQUIRED
            );
            s.with_secret_auth(|a| a.grant_permit(&lid, Instant::now()));
            assert_eq!(
                reveal(&s, mode, &cid, &lid, Some(0)).unwrap(),
                "Stored-Pass-1"
            );
            // A permit for another login doesn't help, and isn't used up by a miss.
            s.with_secret_auth(|a| a.grant_permit("another-login", Instant::now()));
            assert_eq!(
                reveal(&s, mode, &cid, &lid, None).unwrap_err(),
                SECRET_AUTH_REQUIRED
            );
            s.with_secret_auth(SecretAuth::clear);
        }
    }

    #[test]
    fn master_password_unlock_opens_the_password_window_only_without_fast_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let (s, cid, lid) = open_state(&dir);
        // Fast unlock devices: typing the master password to open the vault
        // does not open a window — every access is still confirmed.
        grant_after_password_unlock(&s, SecretAuthMode::Biometric, Instant::now());
        assert!(reveal(&s, SecretAuthMode::Biometric, &cid, &lid, None).is_err());
        grant_after_password_unlock(&s, SecretAuthMode::Pin, Instant::now());
        assert!(reveal(&s, SecretAuthMode::Pin, &cid, &lid, None).is_err());
        // Password-only devices: the window opens and is reusable.
        grant_after_password_unlock(&s, SecretAuthMode::Password, Instant::now());
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, None).unwrap(),
            "Stored-Pass-2"
        );
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, Some(0)).unwrap(),
            "Stored-Pass-1"
        );
        // ... but the window never counts once a fast unlock exists.
        assert!(reveal(&s, SecretAuthMode::Biometric, &cid, &lid, None).is_err());
        // An expired window is closed.
        s.with_secret_auth(|a| {
            a.unlocked_until = Some(Instant::now());
        });
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, None).unwrap_err(),
            SECRET_AUTH_REQUIRED
        );
        // Unknown logins are reported only after the gate.
        grant_after_password_unlock(&s, SecretAuthMode::Password, Instant::now());
        assert!(reveal(&s, SecretAuthMode::Password, &cid, "nope", None)
            .unwrap_err()
            .contains("Login not found"));
        assert!(reveal(&s, SecretAuthMode::Password, &cid, &lid, Some(9))
            .unwrap_err()
            .contains("Login not found"));
    }

    #[test]
    fn saving_a_masked_contact_through_the_app_keeps_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let (s, cid, lid) = open_state(&dir);
        tauri::async_runtime::block_on(async {
            let mut g = s.vault.lock().await;
            let v = g.as_mut().unwrap();
            let mut ui = redact::redacted(v.get_contact(&cid).unwrap().clone());
            ui.credentials[0].label = "Shop (renamed)".into();
            let back = redact::redacted(v.upsert_contact(ui).unwrap());
            assert_eq!(back.credentials[0].password, redact::PASSWORD_MASK);
            let stored = v.get_contact(&cid).unwrap();
            assert_eq!(stored.credentials[0].password, "Stored-Pass-2");
            assert_eq!(stored.credentials[0].label, "Shop (renamed)");
            assert_eq!(stored.credentials[0].password_history.len(), 1);
        });
        grant_after_password_unlock(&s, SecretAuthMode::Password, Instant::now());
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, None).unwrap(),
            "Stored-Pass-2"
        );
    }

    #[test]
    fn locking_clears_password_access_and_unlock_day() {
        let dir = tempfile::tempdir().unwrap();
        let (s, cid, lid) = open_state(&dir);
        assert_eq!(*s.unlocked_on.lock().unwrap(), Some(today()));
        s.with_secret_auth(|a| {
            a.grant_window(Instant::now(), 30);
            a.grant_permit(&lid, Instant::now());
        });
        tauri::async_runtime::block_on(s.lock_all());
        assert!(!s.with_secret_auth(|a| a.allow(&lid, false, Instant::now())));
        assert!(s.unlocked_on.lock().unwrap().is_none());
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, None).unwrap_err(),
            SECRET_AUTH_REQUIRED
        );
        // Even with access granted, a locked vault reveals nothing.
        s.with_secret_auth(|a| a.grant_window(Instant::now(), 30));
        assert_eq!(
            reveal(&s, SecretAuthMode::Password, &cid, &lid, None).unwrap_err(),
            "Vault is locked"
        );
    }

    #[test]
    fn opening_a_vault_applies_its_lock_settings_and_resets_access() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.vault");
        let mut v =
            Vault::create_with_kdf(&p, "T", "correct horse", KdfParams::insecure_for_tests())
                .unwrap();
        v.set_lock_settings(&LockSettings {
            lock_mode: LockMode::Idle,
            auto_lock_minutes: 3,
            secret_unlock_minutes: 7,
        })
        .unwrap();
        let s = AppState::default();
        s.with_secret_auth(|a| a.grant_window(Instant::now(), 30));
        tauri::async_runtime::block_on(s.set_vault(v));
        assert!(!s.lock_daily.load(Ordering::Relaxed));
        assert_eq!(s.backend_limit(), Duration::from_secs(4 * 60));
        assert_eq!(s.secret_unlock_minutes.load(Ordering::Relaxed), 7);
        assert!(s
            .with_secret_auth(|a| a.remaining(Instant::now()))
            .is_none());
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
    fn verbatim_prefix_is_stripped() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\Users\a\v.vault"),
            r"C:\Users\a\v.vault"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\srv\share\v.vault"),
            r"\\srv\share\v.vault"
        );
        assert_eq!(
            strip_verbatim_prefix(r"C:\Users\a\v.vault"),
            r"C:\Users\a\v.vault"
        );
        assert_eq!(strip_verbatim_prefix("/home/a/v.vault"), "/home/a/v.vault");
    }

    #[test]
    fn windows_spellings_of_one_vault_path_match() {
        let a = r"\\?\C:\Users\a\AppData\vaults\Home.vault";
        for b in [
            r"C:\Users\a\AppData\vaults\Home.vault",
            r"c:\users\a\appdata\vaults\home.vault",
            "c:/Users/a/AppData/vaults/Home.vault",
            r"C:\Users\a\AppData\vaults\Home.vault\",
        ] {
            assert_eq!(path_key(a), path_key(b), "{b}");
        }
        assert!(same_path(
            Path::new(a),
            Path::new(r"C:\Users\a\AppData\vaults\Home.vault")
        ));
        assert_ne!(
            path_key(r"C:\Users\a\vaults\Home.vault"),
            path_key(r"C:\Users\a\vaults\Work.vault")
        );
        assert_eq!(
            path_key(r"\\?\UNC\srv\share\v.vault"),
            path_key(r"\\SRV\Share\v.vault")
        );
    }

    #[test]
    fn unix_paths_stay_case_sensitive() {
        assert_ne!(
            path_key("/home/a/Home.vault"),
            path_key("/home/a/home.vault")
        );
        assert_eq!(
            path_key("/home/a/Home.vault/"),
            path_key("/home/a/Home.vault")
        );
        assert_eq!(path_key("/"), "/");
    }

    #[test]
    fn new_passwords_need_eight_chars() {
        assert!(check_new_password("short").is_err());
        assert!(check_new_password("1234567").is_err());
        assert!(check_new_password("12345678").is_ok());
    }
}
