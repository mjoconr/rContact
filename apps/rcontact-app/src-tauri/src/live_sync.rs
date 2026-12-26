//! Live sync: keep one Server-Sent Events connection open to the sync server
//! while a vault is unlocked and sync is set up, so a change made on another
//! device shows up here within a second or two.
//!
//! The stream (`GET /v1/vaults/{id}/events`, rVaultSync v0.2.0+) carries only
//! sequence numbers. Every `ready` / `update` whose `seq` is ahead of what this
//! device has already pulled triggers a *quiet* run of the normal sync engine;
//! if it changed anything locally the UI hears about it through the
//! `sync-remote-updated` event and refreshes itself.
//!
//! Lifecycle: [`restart`] (re)starts the watcher whenever a vault is unlocked
//! or its sync settings change; [`LiveSync::stop`] aborts it when the vault
//! locks or another one is opened, so no task outlives the vault it serves.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use rcontact_core::sse::SyncEvent;
use rcontact_core::sync::{EventsError, SyncClient, SyncReport};
use rcontact_core::vault::SyncConfig;
use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::AppState;

/// Name of the Tauri event the UI listens to.
pub const REMOTE_UPDATED_EVENT: &str = "sync-remote-updated";

/// Reconnect when nothing — not even a ~25 s keepalive — arrived for this long.
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// Reconnect delays in seconds; the last one repeats.
const BACKOFF_SECS: [u64; 5] = [2, 4, 8, 15, 30];

/// Delay before reconnect attempt number `attempt` (0-based): 2 → 4 → 8 → 15 → 30 s, then 30 s.
pub fn backoff_delay(attempt: usize) -> Duration {
    Duration::from_secs(BACKOFF_SECS[attempt.min(BACKOFF_SECS.len() - 1)])
}

/// Payload of [`REMOTE_UPDATED_EVENT`].
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RemoteUpdate {
    pub pulled: usize,
    pub pushed: usize,
    /// Records that really changed locally (our own pushes echoed back don't count).
    pub applied: usize,
    pub conflict_copies: usize,
    /// Server records this sync had to reject (see `SyncReport::rejected`).
    pub rejected: usize,
    pub seq: i64,
}

impl RemoteUpdate {
    /// `Some` only when the sync changed what this device shows, or had to
    /// reject records (which the UI must never hide behind a quiet success).
    pub fn from_report(r: &SyncReport) -> Option<Self> {
        let changed = r.applied > 0
            || r.merged > 0
            || r.conflicts > 0
            || r.conflict_copies > 0
            || r.rejected > 0;
        changed.then_some(Self {
            pulled: r.pulled,
            pushed: r.pushed,
            applied: r.applied,
            conflict_copies: r.conflict_copies,
            rejected: r.rejected,
            seq: r.latest_seq,
        })
    }
}

/// Should a server `seq` start a sync, given the highest `seq` already pulled?
pub fn needs_pull(server_seq: i64, local_last_seq: i64) -> bool {
    server_seq > local_last_seq
}

/// Handle to the (at most one) running watcher plus the sync-in-progress counter.
pub struct LiveSync {
    task: StdMutex<Vec<JoinHandle<()>>>,
    /// Wakes a watcher that is sleeping in backoff or parked after a 401/403.
    wake: Arc<Notify>,
    /// Number of syncs currently running or queued on the vault lock.
    running: AtomicUsize,
}

impl Default for LiveSync {
    fn default() -> Self {
        Self {
            task: StdMutex::new(Vec::new()),
            wake: Arc::new(Notify::new()),
            running: AtomicUsize::new(0),
        }
    }
}

/// Marks a sync as in progress for as long as it lives.
pub struct SyncRunning<'a>(&'a AtomicUsize);

impl Drop for SyncRunning<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl LiveSync {
    /// Abort the watcher (vault locked / switched / sync settings changed).
    pub fn stop(&self) {
        if let Ok(mut t) = self.task.lock() {
            for h in t.drain(..) {
                h.abort();
            }
        }
    }

    /// Nudge a watcher that is waiting to reconnect (after a successful manual
    /// or foreground sync, so it doesn't sit out its backoff).
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// A manual sync is starting: always allowed, but visible to quiet syncs.
    pub fn begin_manual(&self) -> SyncRunning<'_> {
        self.running.fetch_add(1, Ordering::SeqCst);
        SyncRunning(&self.running)
    }

    /// A quiet (background) sync wants to start: `None` if one is already running.
    pub fn try_begin_quiet(&self) -> Option<SyncRunning<'_>> {
        self.running
            .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| SyncRunning(&self.running))
    }

    fn install(&self, handle: JoinHandle<()>) {
        if let Ok(mut t) = self.task.lock() {
            t.push(handle);
        }
    }
}

/// (Re)start the watcher for the vault that is currently unlocked: stops any
/// old one first, and starts a new one only if that vault has sync configured.
pub async fn restart(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.live.stop();
    let target = {
        let guard = state.vault.lock().await;
        guard.as_ref().and_then(|v| {
            let cfg = v.sync_config().ok().flatten()?;
            Some((v.vault_id().to_string(), cfg))
        })
    };
    let wake = state.live.wake.clone();
    if let Some((vault_id, cfg)) = target {
        let handle = tauri::async_runtime::spawn(watch(app.clone(), wake.clone(), vault_id, cfg));
        state.live.install(handle);
    }
    let linked_targets: Vec<(String, SyncConfig)> = {
        let linked = state.linked.lock().unwrap();
        linked
            .values()
            .filter_map(|v| {
                let cfg = v.sync_config().ok().flatten()?;
                Some((v.vault_id().to_string(), cfg))
            })
            .collect()
    };
    for (vault_id, cfg) in linked_targets {
        let handle = tauri::async_runtime::spawn(watch(app.clone(), wake.clone(), vault_id, cfg));
        state.live.install(handle);
    }
}

/// Run one quiet sync on behalf of the watcher. Returns `false` when it was
/// skipped or failed; the next event / foreground sync simply tries again.
async fn quiet_sync(app: &AppHandle, server_seq: i64) {
    let state = app.state::<AppState>();
    let Some(_running) = state.live.try_begin_quiet() else {
        return; // a manual or foreground sync is already doing the work
    };
    // Sync whichever open vault this event belongs to (main or linked), then
    // also sync the others so the combined list stays current.
    let report = match crate::linked_session::sync_main_and_linked(&state, false).await {
        Ok(r) => r,
        Err(e) => {
            if crate::remote_wipe::error_is_access_lost(&e) {
                crate::remote_wipe::wipe_after_sync_error(app, &e).await;
            }
            return;
        }
    };
    let _ = server_seq;
    if let Some(update) = RemoteUpdate::from_report(&report) {
        let _ = app.emit(REMOTE_UPDATED_EVENT, update);
    }
}

async fn sleep_or_wake(wake: &Notify, delay: Duration) {
    tokio::select! {
        _ = tokio::time::sleep(delay) => {}
        _ = wake.notified() => {}
    }
}

async fn local_seq_for(app: &AppHandle, vault_id: Option<&str>) -> Option<i64> {
    let state = app.state::<AppState>();
    if let Some(id) = vault_id {
        let main = state.vault.lock().await;
        if main.as_ref().is_some_and(|v| v.vault_id() == id) {
            return main.as_ref().map(|v| v.last_seq().unwrap_or(0));
        }
        drop(main);
        let linked = state.linked.lock().unwrap();
        return linked.get(id).map(|v| v.last_seq().unwrap_or(0));
    }
    let guard = state.vault.lock().await;
    guard.as_ref().map(|v| v.last_seq().unwrap_or(0))
}

/// The watcher task: connect, react to events, reconnect with capped backoff.
async fn watch(app: AppHandle, wake: Arc<Notify>, vault_id: String, cfg: SyncConfig) {
    let Ok(client) = SyncClient::from_config(&cfg) else {
        return;
    };
    let mut attempt = 0usize;
    loop {
        match client.open_events(&vault_id, IDLE_TIMEOUT).await {
            // Older server (rVaultSync v0.1.0): no live push. Quietly give up
            // for this session; foreground / periodic / manual sync still work.
            Err(EventsError::Unsupported) => return,
            // Token rejected: stop hammering the server until settings change
            // (that restarts us) or a manual / foreground sync succeeds.
            Err(EventsError::Unauthorized) => {
                wake.notified().await;
                attempt = 0;
                continue;
            }
            Err(EventsError::TokenRevoked) => {
                crate::remote_wipe::wipe_vault_access(&app, &vault_id, "token_revoked").await;
                return;
            }
            Err(EventsError::VaultWiped) => {
                crate::remote_wipe::wipe_vault_access(&app, &vault_id, "vault_wiped").await;
                return;
            }
            Err(EventsError::Other(_)) => {}
            Ok(mut stream) => {
                // Any `Ok(None)` (server closed) or `Err` (idle / network) ends
                // the loop and falls through to the backoff + reconnect below.
                while let Ok(Some(ev)) = stream.next_event().await {
                    if ev.is_access_lost() {
                        let reason = match &ev {
                            SyncEvent::TokenRevoked { .. } => "token_revoked",
                            _ => "vault_wiped",
                        };
                        crate::remote_wipe::wipe_vault_access(&app, &vault_id, reason).await;
                        return;
                    }
                    if matches!(ev, SyncEvent::Ready { .. }) {
                        attempt = 0;
                    }
                    let Some(local) = local_seq_for(&app, Some(&vault_id)).await else {
                        return; // vault was locked underneath us
                    };
                    if needs_pull(ev.seq(), local) {
                        quiet_sync(&app, ev.seq()).await;
                    }
                }
            }
        }
        sleep_or_wake(&wake, backoff_delay(attempt)).await;
        attempt = attempt.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_is_2_4_8_15_30_then_capped() {
        let secs: Vec<u64> = (0..8).map(|i| backoff_delay(i).as_secs()).collect();
        assert_eq!(secs, vec![2, 4, 8, 15, 30, 30, 30, 30]);
        assert_eq!(backoff_delay(usize::MAX).as_secs(), 30);
    }

    #[test]
    fn only_a_newer_server_seq_needs_a_pull() {
        assert!(needs_pull(1104, 1103));
        assert!(!needs_pull(1103, 1103));
        assert!(!needs_pull(10, 1103));
    }

    #[test]
    fn remote_update_only_when_something_changed_locally() {
        let echo = SyncReport {
            pulled: 3, // our own pushes coming back
            pushed: 3,
            latest_seq: 9,
            ..SyncReport::default()
        };
        assert_eq!(RemoteUpdate::from_report(&echo), None);
        let changed = SyncReport {
            pulled: 2,
            applied: 2,
            latest_seq: 11,
            ..SyncReport::default()
        };
        let u = RemoteUpdate::from_report(&changed).unwrap();
        assert_eq!((u.pulled, u.applied, u.seq), (2, 2, 11));
        let merged = SyncReport {
            merged: 1,
            ..SyncReport::default()
        };
        assert!(RemoteUpdate::from_report(&merged).is_some());
        let rejected = SyncReport {
            pulled: 1,
            rejected: 1,
            ..SyncReport::default()
        };
        assert_eq!(RemoteUpdate::from_report(&rejected).unwrap().rejected, 1);
    }

    #[test]
    fn quiet_sync_is_skipped_while_another_runs() {
        let live = LiveSync::default();
        let q = live.try_begin_quiet().expect("first quiet sync may start");
        assert!(live.try_begin_quiet().is_none());
        drop(q);
        let m = live.begin_manual();
        assert!(live.try_begin_quiet().is_none());
        drop(m);
        assert!(live.try_begin_quiet().is_some());
    }
}
