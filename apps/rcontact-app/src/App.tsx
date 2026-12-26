import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { backend, errorText } from "./api";
import { AlphabetBar, ContactTable, MobileList } from "./components/ContactList";
import { ContactDetail, type Tab } from "./components/ContactDetail";
import {
  EmergencySheet,
  ImportDialog,
  ImportResultDialog,
  NewVaultDialog,
  SettingsDialog,
  type SettingsTab,
  MoveDialog,
} from "./components/Dialogs";
import { ConfirmDialog, type ConfirmRequest } from "./components/ConfirmDialog";
import { Modal } from "./components/Modal";
import { openExistingVault, useKnownVaults, VaultManager, VaultSwitcher } from "./components/Vaults";
import { RecentlyDeleted } from "./components/RecentlyDeleted";
import { MoreMenu } from "./components/MoreMenu";
import { SearchBox } from "./components/SearchBox";
import { SyncButton, type SyncButtonState } from "./components/SyncButton";
import { syncRejectedText, VaultWarnings } from "./components/VaultWarnings";
import { LockScreen } from "./components/LockScreen";
import { UpdateDialog, useUpdater, type Updater } from "./components/UpdateDialog";
import { useDailyLock, useIdleTimer, useIsMobile, useIsMobileApp } from "./hooks";
import { SecretAuthPrompt } from "./secretAuth";
import type {
  Contact,
  ContactSummary,
  CredentialSuggestion,
  ImportStats,
  NoteScan,
  LockSettings,
  RemoteUpdate,
  VaultInfo,
} from "./types";
import { contactKey, contactLivesInMemberVault, DEFAULT_LOCK_SETTINGS, newContact, parseContactKey, TRASH_RETENTION_DAYS } from "./types";
/** Returning to the app triggers a catch-up sync, at most this often. */
const FOREGROUND_SYNC_MIN_MS = 5000;

// Settings gear in the top bar. Drawn as an inline SVG (same stroke style as the
// Sync and microphone icons) because the Unicode ⚙ glyph renders tiny on iOS.
function GearIcon() {
  return (
    <svg
      className="gear-icon"
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
      <circle cx="12" cy="12" r="3" />
    </svg>
  );
}

export default function App() {
  const [vault, setVault] = useState<VaultInfo | null>(null);
  const [preselect, setPreselect] = useState<string | null>(null);
  const [importStats, setImportStats] = useState<ImportStats | null>(null);
  const [ready, setReady] = useState(false);
  // One shared updater (desktop only): the startup check and manual checks (lock screen /
  // Settings) all open the same centered "Update Available" dialog, rendered for both the
  // locked and the unlocked app.
  const updater = useUpdater();
  /** Why the vault locked by itself (shown on the lock screen), if it did. */
  const [lockNotice, setLockNotice] = useState("");

  // Come back to the open vault after any lock (idle, new day, Lock button). The vault list
  // file (Rust side) remembers it for the next launch.
  useEffect(() => {
    if (vault) setPreselect(vault.path);
  }, [vault?.path]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    backend
      .vaultInfo()
      .then(setVault)
      .catch(() => setVault(null))
      .finally(() => setReady(true));
  }, []);

  // The Rust side auto-locks on its own after idling; follow it to the lock screen.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let alive = true;
    backend
      .onBackendLocked((reason) => {
        setLockNotice(lockReasonText(reason));
        setVault(null);
      })
      .then((u) => (alive ? (unlisten = u) : u()))
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  // Closing the desktop window hides it; auto-lock still runs. When the window
  // is shown again, drop any unlocked UI if the backend already locked.
  useEffect(() => {
    const syncLock = () => {
      if (document.visibilityState !== "visible") return;
      backend
        .vaultInfo()
        .then((info) => {
          if (!info) setVault(null);
        })
        .catch(() => setVault(null));
    };
    document.addEventListener("visibilitychange", syncLock);
    window.addEventListener("focus", syncLock);
    return () => {
      document.removeEventListener("visibilitychange", syncLock);
      window.removeEventListener("focus", syncLock);
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let alive = true;
    backend
      .onAccessLost((n) => {
        if (n.main) {
          setLockNotice(n.message);
          setVault(null);
        } else {
          void backend.vaultInfo().then((v) => {
            if (v) setVault(v);
          });
        }
      })
      .then((u) => (alive ? (unlisten = u) : u()))
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  const unlocked = (v: VaultInfo, stats?: ImportStats) => {
    setLockNotice("");
    setVault(v);
    setImportStats(stats ?? null);
  };

  if (!ready) return null;
  if (!vault)
    return (
      <>
        <LockScreen
          preselect={preselect}
          onUnlocked={unlocked}
          notice={lockNotice}
          installing={updater.installing}
          manualCheck={updater.manualCheck}
          onCheckForUpdate={updater.checkNow}
        />
        <UpdateDialog updater={updater} />
      </>
    );
  return (
    <>
      <MainWindow
        key={vault.path}
        vault={vault}
        setVault={setVault}
        onLock={async (switchTo, reason) => {
          await backend.lockVault();
          setLockNotice(reason ? lockReasonText(reason) : "");
          setPreselect(switchTo ?? vault.path);
          setVault(null);
        }}
        onOpened={unlocked}
        onVaultDeleted={() => {
          // The backend already closed and removed the vault; make sure nothing stays unlocked.
          void backend.lockVault().catch(() => {});
          setPreselect(null);
          setVault(null);
        }}
        updater={updater}
      />
      <UpdateDialog updater={updater} />
      {importStats && <ImportResultDialog stats={importStats} onClose={() => setImportStats(null)} />}
    </>
  );
}

/** Lock-screen note for a lock the app did by itself. */
function lockReasonText(reason: string): string {
  if (reason === "new-day") return "Locked for the new day — unlock once to keep going.";
  if (reason === "idle") return "Locked after inactivity.";
  return "";
}

function MainWindow(props: {
  vault: VaultInfo;
  setVault: (v: VaultInfo) => void;
  /** Lock the vault; `reason` ("new-day" / "idle") is shown on the lock screen. */
  onLock: (switchTo?: string, reason?: string) => void;
  onOpened: (v: VaultInfo, stats?: ImportStats) => void;
  onVaultDeleted: () => void;
  updater: Updater;
}) {
  const { vault } = props;
  const mobile = useIsMobile();
  /** iPhone / iPad / Android app (not just a narrow window): no Open Existing Vault there. */
  const mobileApp = useIsMobileApp();
  const { known: knownVaults, reload: reloadVaults } = useKnownVaults();
  const [query, setQuery] = useState("");
  const [letter, setLetter] = useState("All");
  const [list, setList] = useState<ContactSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [saved, setSaved] = useState<Contact | null>(null);
  const [draft, setDraft] = useState<Contact | null>(null);
  const [scan, setScan] = useState<NoteScan | null>(null);
  const [tab, setTab] = useState<Tab>("Overview");
  const [isNew, setIsNew] = useState(false);
  const [mobileView, setMobileView] = useState<"list" | "detail">("list");
  const [toast, setToast] = useState("");
  const [syncState, setSyncState] = useState<{ busy: boolean; text: string }>({ busy: false, text: vault.has_sync ? "Not synced yet" : "Sync off" });
  const [lastSynced, setLastSynced] = useState<number | null>(null);
  const [syncOffline, setSyncOffline] = useState(false);
  /** Last sync error (tooltip / banner); cleared by the next good sync. */
  const [syncError, setSyncError] = useState("");
  /** Short green-tick confirmation after a manual sync. */
  const [syncOk, setSyncOk] = useState(false);
  const syncOkTimer = useRef<number>(0);
  /** Server records the latest sync had to reject; > 0 keeps a warning banner up. */
  const [syncRejected, setSyncRejected] = useState(vault.sync_rejected ?? 0);
  useEffect(() => {
    setSyncRejected(vault.sync_rejected ?? 0);
  }, [vault.path, vault.sync_rejected]);
  const [, setNowTick] = useState(0);
  const [dialog, setDialog] = useState<"new" | "import" | "settings" | "share" | "sheet" | "trash" | "manage" | null>(null);
  // Which Settings tab opens first; sync entry points land on Sync, as they did when Sync was at the top.
  const [settingsTab, setSettingsTab] = useState<SettingsTab | undefined>(undefined);
  const toastTimer = useRef<number>(0);
  const [confirm, setConfirm] = useState<ConfirmRequest | null>(null);
  const [relinkId, setRelinkId] = useState<string | null>(null);
  const [relinkPw, setRelinkPw] = useState("");

  const [lockSettings, setLockSettings] = useState<LockSettings>(DEFAULT_LOCK_SETTINGS);
  useEffect(() => {
    let alive = true;
    backend
      .getLockSettings()
      .then((s) => alive && setLockSettings(s))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [vault.path]);

  const notify = useCallback((msg: string) => {
    setToast(msg);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(""), 4000);
  }, []);

  const dirty = useMemo(() => JSON.stringify(saved) !== JSON.stringify(draft) && draft !== null, [saved, draft]);

  // Whole-vault lock: once per app launch / calendar day (default), or after the idle
  // timeout when picked in Settings → Security. The Rust side enforces both a minute later.
  const idleMode = lockSettings.lock_mode === "idle";
  useIdleTimer(lockSettings.auto_lock_minutes, idleMode, () => props.onLock(undefined, "idle"));
  const pending = useRef<{ draft: Contact | null; dirty: boolean }>({ draft: null, dirty: false });
  pending.current = { draft, dirty };
  useDailyLock(!idleMode, () => {
    void (async () => {
      // A new day started: save unsaved edits first, then lock.
      const { draft: d, dirty: unsaved } = pending.current;
      if (unsaved && d) await backend.saveContact(d).catch(() => {});
      props.onLock(undefined, "new-day");
    })();
  });

  const refreshList = useCallback(async () => {
    try {
      setList(await backend.listContacts(query, letter === "All" ? null : letter));
      // Keep the contact / Recently Deleted counts right after syncs and restores.
      const fresh = await backend.vaultInfo();
      if (
        fresh &&
        (fresh.contact_count !== vault.contact_count ||
          fresh.trash_count !== vault.trash_count ||
          fresh.sync_rejected !== vault.sync_rejected ||
          JSON.stringify(fresh.quarantined) !== JSON.stringify(vault.quarantined) ||
          JSON.stringify(fresh.linked_vaults) !== JSON.stringify(vault.linked_vaults) ||
          JSON.stringify(fresh.link_notices) !== JSON.stringify(vault.link_notices))
      ) {
        props.setVault(fresh);
      }
    } catch (e) {
      notify(errorText(e));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, letter, notify, vault.contact_count, vault.trash_count, vault.sync_rejected, vault.quarantined]);

  useEffect(() => {
    const t = window.setTimeout(refreshList, 120);
    return () => window.clearTimeout(t);
  }, [refreshList]);

  useEffect(() => {
    void reloadVaults();
  }, [vault.path, vault.vault_id, vault.name, reloadVaults]);

  // Ask before throwing away unsaved edits. If nothing changed, run `action`
  // straight away; otherwise show the in-app "Discard changes?" dialog.
  const confirmDiscard = (action: () => void) => {
    if (!dirty) {
      action();
      return;
    }
    setConfirm({
      title: "Discard changes?",
      message: "You have unsaved changes to this contact. If you continue, they will be lost.",
      confirmLabel: "Discard",
      cancelLabel: "Keep editing",
      danger: true,
      onConfirm: action,
    });
  };

  const load = async (key: string) => {
    const { vaultId, id } = parseContactKey(key);
    const [c, s] = await Promise.all([backend.getContact(id, vaultId), backend.scanNotes(id, vaultId)]);
    setSaved(c);
    setDraft(c);
    setScan(s);
    setIsNew(false);
  };

  const select = async (key: string) => {
    if (key === selectedId && !isNew) {
      if (mobile) setMobileView("detail");
      return;
    }
    confirmDiscard(() => void openSelected(key));
  };

  // Enter in the search box: select the first match and hand the keyboard to the list. Looks the list up
  // afresh because the visible one is debounced and may lag the last keystroke.
  const jumpToFirstMatch = async () => {
    try {
      const fresh = await backend.listContacts(query, letter === "All" ? null : letter);
      if (fresh.length === 0) return;
      const wasDirty = dirty;
      await select(contactKey(fresh[0]));
      // With unsaved edits the "Discard changes?" dialog is up; leave the keyboard to it.
      if (!wasDirty) document.getElementById("contact-table")?.focus({ preventScroll: true });
    } catch (e) {
      notify(errorText(e));
    }
  };

  const openSelected = async (key: string) => {
    try {
      setSelectedId(key);
      setTab("Overview");
      await load(key);
      if (mobile) setMobileView("detail");
    } catch (e) {
      notify(errorText(e));
    }
  };

  // Auto-select the first contact on desktop.
  useEffect(() => {
    if (!mobile && !selectedId && !isNew && list.length > 0) select(contactKey(list[0]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list, mobile]);

  const onNew = () => confirmDiscard(startNew);

  const startNew = () => {
    const c = newContact();
    c.vault_id = vault.vault_id;
    setSelectedId(null);
    setSaved(c);
    setDraft(c);
    setScan(null);
    setIsNew(true);
    setTab("Record");
    if (mobile) setMobileView("detail");
  };

  const onSave = async () => {
    if (!draft) return;
    try {
      const c = await backend.saveContact(draft);
      setSelectedId(contactKey(c));
      setSaved(c);
      setDraft(c);
      setIsNew(false);
      setScan(await backend.scanNotes(c.id, c.vault_id));
      await refreshList();
      props.setVault({ ...vault, contact_count: isNew ? vault.contact_count + 1 : vault.contact_count });
      notify("Saved");
      scheduleSync();
    } catch (e) {
      notify(errorText(e));
    }
  };

  const onDelete = () => {
    if (!saved || isNew) return;
    const id = saved.id;
    const vaultId = saved.vault_id;
    const name = [saved.first_name, saved.last_name].filter(Boolean).join(" ") || saved.company || "this contact";
    setConfirm({
      title: "Move to Recently Deleted?",
      message: (
        <>
          Move <strong>"{name}"</strong> to Recently Deleted? You can restore it for {TRASH_RETENTION_DAYS} days before it is
          permanently removed.
        </>
      ),
      confirmLabel: "Move to Trash",
      danger: true,
      onConfirm: () => void trashContact(id, vaultId),
    });
  };

  const trashContact = async (id: string, vaultId?: string) => {
    try {
      await backend.trashContact(id, vaultId);
      setSelectedId(null);
      setSaved(null);
      setDraft(null);
      setScan(null);
      setMobileView("list");
      await refreshList();
      notify("Moved to Recently Deleted");
      scheduleSync();
    } catch (e) {
      notify(errorText(e));
    }
  };

  // Something changed in Recently Deleted (restore / permanent delete).
  const onTrashChanged = async (message: string) => {
    await refreshList();
    notify(message);
    scheduleSync();
  };

  const trashLabel = vault.trash_count > 0 ? `Recently Deleted (${vault.trash_count})` : "Recently Deleted";
  const trashButton = (
    <button className="trash-link" onClick={() => setDialog("trash")} title="Restore or permanently delete removed contacts">
      🗑 {trashLabel}
    </button>
  );

  const onCancel = () => {
    if (isNew) {
      setDraft(null);
      setSaved(null);
      setIsNew(false);
      setMobileView("list");
    } else {
      setDraft(saved);
    }
  };

  const onExtract = async (s: CredentialSuggestion) => {
    if (!saved) return;
    try {
      const c = await backend.extractCredential(saved.id, s, saved.vault_id);
      setSaved(c);
      setDraft(c);
      setScan(await backend.scanNotes(c.id, c.vault_id));
      await refreshList();
      notify(
        `Saved "${s.label}" as a secure login. In the note, only the ${s.is_pin ? "PIN" : "password"} was replaced with [moved to Login: …]; the rest of the note is unchanged.`,
      );
    } catch (e) {
      notify(errorText(e));
    }
  };

  const onCleanMoved = async () => {
    if (!saved) return;
    const n = scan?.already_moved ?? 0;
    try {
      const c = await backend.cleanMovedSecrets(saved.id, saved.vault_id);
      setSaved(c);
      setDraft(c);
      setScan(await backend.scanNotes(c.id, c.vault_id));
      await refreshList();
      notify(
        `Removed ${n} already-moved password${n === 1 ? "" : "s"} from the notes. Each was replaced with [moved to Login: …]; the rest of the note is unchanged.`,
      );
    } catch (e) {
      notify(errorText(e));
    }
  };

  // ---------------------------------------------------------------- sync
  // Manual "⟳ Sync" shows errors; background syncs (after unlock, after a
  // save/delete, every 5 minutes) are silent and only update the status text.
  const syncing = useRef(false);
  const runSync = async (quiet: boolean) => {
    if (syncing.current) return;
    if (quiet && !vault.has_sync) return;
    if (!quiet) {
      const cfg = await backend.getSyncConfig().catch(() => null);
      if (!cfg) {
        setSettingsTab("sync");
        setDialog("settings");
        return;
      }
    }
    syncing.current = true;
    setSyncState({ busy: true, text: "Syncing…" });
    try {
      const r = await backend.syncNow();
      setLastSynced(Date.now());
      setSyncOffline(false);
      setSyncError("");
      setSyncState({ busy: false, text: "" });
      setSyncRejected(r.rejected);
      if (!quiet && r.rejected === 0) {
        setSyncOk(true);
        window.clearTimeout(syncOkTimer.current);
        syncOkTimer.current = window.setTimeout(() => setSyncOk(false), 1500);
      }
      if (r.rejected > 0) notify(`Sync finished with a warning: ${syncRejectedText(r.rejected)}`);
      else if (r.conflict_copies > 0) notify(`${r.conflict_copies} contact(s) were changed on two devices — a copy of each was kept.`);
      else if (!quiet && r.pulled > 0) notify(`Sync: ${r.pulled} change(s) received, ${r.pushed} sent.`);
      if (r.pulled > 0 || r.rejected > 0 || !quiet) {
        await refreshList();
        if (selectedIdRef.current && !dirtyRef.current) await load(selectedIdRef.current).catch(() => {});
      }
    } catch (e) {
      setSyncOffline(true);
      setSyncError(errorText(e));
      setSyncState({ busy: false, text: quiet ? "Offline — will retry" : "Sync failed" });
      if (!quiet) notify(`Sync failed: ${errorText(e)}`);
    } finally {
      syncing.current = false;
    }
  };
  // Top-bar sync icon: not set up → open Settings → Sync; otherwise sync now.
  const onSync = () => {
    if (!vault.has_sync) {
      setSettingsTab("sync");
      setDialog("settings");
      return;
    }
    void runSync(false);
  };
  const syncRef = useRef(runSync);
  syncRef.current = runSync;
  const selectedIdRef = useRef(selectedId);
  selectedIdRef.current = selectedId;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const debounce = useRef<number>(0);
  const scheduleSync = useCallback(() => {
    window.clearTimeout(debounce.current);
    debounce.current = window.setTimeout(() => syncRef.current(true), 3000);
  }, []);

  // Live sync: the backend holds an SSE connection to the server and runs a
  // quiet sync when another device pushes. When that changed anything here,
  // refresh the list + counts, and the open contact only if it has no unsaved
  // edits (never clobber what the user is typing).
  const onRemoteUpdated = async (u: RemoteUpdate) => {
    if (!syncing.current) {
      setLastSynced(Date.now());
      setSyncOffline(false);
      setSyncError("");
      setSyncState({ busy: false, text: "" });
    }
    setSyncRejected(u.rejected ?? 0);
    await refreshList();
    const id = selectedIdRef.current;
    if (id && !dirtyRef.current) await load(id).catch(() => {});
  };
  const remoteRef = useRef(onRemoteUpdated);
  remoteRef.current = onRemoteUpdated;
  useEffect(() => {
    if (!vault.has_sync) return;
    let alive = true;
    let unlisten: (() => void) | null = null;
    backend
      .onRemoteUpdated((u) => void remoteRef.current(u))
      .then((u) => (alive ? (unlisten = u) : u()))
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [vault.has_sync, vault.path]);

  // Foreground / resume: iOS freezes sockets in the background, and a desktop
  // window may have been hidden for hours, so catch up the moment the app is
  // visible again. At most once per 5 s, and never on top of a running sync.
  const lastForegroundSync = useRef(0);
  useEffect(() => {
    if (!vault.has_sync) return;
    const catchUp = () => {
      if (document.visibilityState !== "visible") return;
      const now = Date.now();
      if (syncing.current || now - lastForegroundSync.current < FOREGROUND_SYNC_MIN_MS) return;
      lastForegroundSync.current = now;
      void syncRef.current(true);
    };
    document.addEventListener("visibilitychange", catchUp);
    window.addEventListener("focus", catchUp);
    return () => {
      document.removeEventListener("visibilitychange", catchUp);
      window.removeEventListener("focus", catchUp);
    };
  }, [vault.has_sync, vault.path]);

  useEffect(() => {
    if (!vault.has_sync) return;
    const first = window.setTimeout(() => syncRef.current(true), 1500);
    const every = window.setInterval(() => syncRef.current(true), 5 * 60 * 1000);
    const tick = window.setInterval(() => setNowTick((n) => n + 1), 30 * 1000);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
      window.clearInterval(tick);
      window.clearTimeout(debounce.current);
      window.clearTimeout(syncOkTimer.current);
    };
  }, [vault.has_sync, vault.path]);

  const syncText = (() => {
    if (syncState.busy) return "Syncing…";
    if (!vault.has_sync) return "Sync off";
    if (syncOffline) return syncState.text || "Offline — will retry";
    if (lastSynced && syncRejected > 0) return "Synced with warnings";
    if (lastSynced) {
      const mins = Math.floor((Date.now() - lastSynced) / 60000);
      return mins < 1 ? "Synced just now" : mins < 60 ? `Synced ${mins}m ago` : `Synced ${Math.floor(mins / 60)}h ago`;
    }
    return syncState.text || "Not synced yet";
  })();

  const syncButtonState: SyncButtonState = !vault.has_sync
    ? "off"
    : syncState.busy
      ? "syncing"
      : syncOffline
        ? "error"
        : syncOk
          ? "ok"
          : "idle";
  const syncButtonTitle = !vault.has_sync
    ? "Set up sync"
    : syncState.busy
      ? "Syncing…"
      : syncOffline
        ? `Sync failed${syncError ? `: ${syncError}` : ""} — tap to try again`
        : syncOk
          ? `Synced${lastSynced ? ` at ${new Date(lastSynced).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}` : ""}`
          : syncText === "Not synced yet"
            ? "Sync now"
            : `Sync now (${syncText.charAt(0).toLowerCase()}${syncText.slice(1)})`;

  // Switching always locks the open vault and asks for the chosen one (lock-on-switch).
  const switchVault = (path: string) => {
    if (path === vault.path) return;
    confirmDiscard(() => props.onLock(path));
  };
  const startNewVault = () => confirmDiscard(() => setDialog("new"));
  /** Computer only: add a .vault file from anywhere on disk, then switch to it. */
  const openExisting = async () => {
    try {
      const added = await openExistingVault();
      if (!added) return;
      await reloadVaults();
      if (added.vault_id && added.vault_id === vault.vault_id) return notify("That vault is already open.");
      setDialog(null);
      switchVault(added.path);
    } catch (e) {
      notify(errorText(e));
    }
  };
  const openExistingAction = mobileApp ? undefined : () => void openExisting();
  const vaultManager = (
    <VaultManager
      known={knownVaults}
      reload={reloadVaults}
      openPath={vault.path}
      openVaultId={vault.vault_id}
      onSwitch={(p) => {
        setDialog(null);
        switchVault(p);
      }}
      onRenamedOpen={(v) => props.setVault(v)}
      onNew={startNewVault}
      onOpenExisting={openExistingAction}
      openVault={vault}
      onLinked={async (v) => {
        props.setVault(v);
        await refreshList();
      }}
    />
  );

  // On a phone the search box only belongs to the contact list; inside a contact it just eats height.
  const hideSearch = mobile && !!draft && mobileView === "detail";

  const topBar = (
    <>
    <header className="topbar">
      <div className="tb-group">
        <span className="app-mark" title="rContact">☎</span>
        <VaultSwitcher
          current={vault}
          vaults={knownVaults?.vaults ?? []}
          onSwitch={switchVault}
          onNew={startNewVault}
          onOpenExisting={openExistingAction}
          onManage={() => setDialog("manage")}
        />
      </div>
      {!hideSearch && (
        <SearchBox value={query} onChange={setQuery} onEnter={mobile ? undefined : () => void jumpToFirstMatch()} />
      )}
      <div className="tb-group">
        <SyncButton state={syncButtonState} title={syncButtonTitle} onClick={onSync} />
        {!mobile && <span className={`sync-status ${syncOffline ? "offline" : ""}`}>{syncText}</span>}
        <button
          onClick={() => {
            setSettingsTab(undefined);
            setDialog("settings");
          }}
          className="settings-btn"
          aria-label="Settings"
          title="Settings"
        >
          <GearIcon />
        </button>
        <button className="lock-btn" onClick={() => confirmDiscard(() => props.onLock())}>
          🔒 {mobile ? "" : "Lock Vault"}
        </button>
      </div>
    </header>
    </>
  );

  const goBack = () =>
    confirmDiscard(() => {
      setMobileView("list");
      setDraft(saved);
    });
  const memberContact = contactLivesInMemberVault(vault, saved?.vault_id);
  const onMove = () => {
    if (memberContact) {
      notify("Contacts in a shared member vault cannot be moved or copied out.");
      return;
    }
    dirty ? notify("Please Save your changes first.") : setDialog("share");
  };
  const canActOnSaved = !isNew && !!saved;

  // Phone toolbar: Back on the left, Cancel (only while editing) + Save on the right, and the
  // rarely used / risky actions tucked in a "⋯" menu so Delete can't be hit by accident.
  const mobileActionBar = (
    <div className="actionbar actionbar-mobile">
      <button className="back" onClick={goBack}>
        ‹ Back
      </button>
      <span className="actionbar-spacer" aria-hidden="true" />
      {dirty && (
        <span className="unsaved" role="status" aria-label="Unsaved changes">
          ●
        </span>
      )}
      {(dirty || isNew) && <button onClick={onCancel}>Cancel</button>}
      <button className="primary" onClick={onSave} disabled={!dirty && !isNew}>
        Save
      </button>
      <MoreMenu
        items={[
          { key: "new", label: "New contact", onSelect: onNew },
          { key: "move", label: "Move to vault…", onSelect: onMove, disabled: !canActOnSaved || memberContact },
          { key: "delete", label: "Delete contact", onSelect: onDelete, disabled: !canActOnSaved, danger: true, separated: true },
        ]}
      />
    </div>
  );

  const actionBar = (
    <div className="actionbar">
      <button onClick={onNew}>New</button>
      <button className="primary" onClick={onSave} disabled={!dirty && !isNew}>
        Save
      </button>
      <button onClick={onCancel} disabled={!dirty && !isNew}>
        Cancel
      </button>
      {!memberContact && (
        <button
          onClick={onMove}
          disabled={!canActOnSaved}
          title="Move this contact to another vault (e.g. a shared company vault)"
        >
          ⇪ Move…
        </button>
      )}
      {dirty && <span className="unsaved">● unsaved changes</span>}
      {/* Delete sits at the far end of the toolbar, away from Save, and is
          styled quietly so it is hard to press by accident. */}
      <span className="actionbar-spacer" aria-hidden="true" />
      <button className="btn-danger-ghost delete-btn" onClick={onDelete} disabled={isNew || !saved}>
        Delete
      </button>
    </div>
  );

  const detail = draft ? (
    <ContactDetail
      vault={vault}
      draft={draft}
      setDraft={setDraft}
      scan={scan}
      tab={tab}
      setTab={setTab}
      isNew={isNew}
      dirty={dirty}
      onExtract={onExtract}
      onCleanMoved={onCleanMoved}
      notify={notify}
    />
  ) : (
    <div className="empty-detail muted">Select a contact on the left, or press New.</div>
  );

  return (
    <div className={`app ${mobile ? "mobile" : "desktop"}`}>
      {topBar}
      <VaultWarnings syncRejected={syncRejected} quarantined={vault.quarantined ?? []} />
      {(vault.link_notices ?? []).map((n) => (
        <div key={n.target_vault_id} className="banner warn link-notice" role="status">
          <span>{n.message}</span>
          <span className="vault-confirm-actions">
            {n.problem === "unlock_failed" && relinkId !== n.target_vault_id && (
              <button onClick={() => setRelinkId(n.target_vault_id)}>Re-enter password</button>
            )}
            {n.problem === "unlock_failed" && relinkId === n.target_vault_id && (
              <form
                className="vault-rename"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!relinkPw) return;
                  void backend
                    .relinkVault(n.target_vault_id, relinkPw)
                    .then(async (v) => {
                      setRelinkId(null);
                      setRelinkPw("");
                      props.setVault(v);
                      await refreshList();
                      notify(`Unlocked ${n.display_name || "the linked vault"}.`);
                    })
                    .catch((e) => notify(errorText(e)));
                }}
              >
                <input
                  type="password"
                  value={relinkPw}
                  onChange={(e) => setRelinkPw(e.target.value)}
                  aria-label={`${n.display_name || "Linked vault"} master password`}
                  autoComplete="off"
                />
                <button className="primary" type="submit" disabled={!relinkPw}>
                  Unlock
                </button>
                <button type="button" onClick={() => setRelinkId(null)}>
                  Cancel
                </button>
              </form>
            )}
            <button
              onClick={() =>
                void backend
                  .unlinkVault(n.target_vault_id)
                  .then(async (v) => {
                    props.setVault(v);
                    await refreshList();
                    notify(`Unlinked ${n.display_name || "the vault"}.`);
                  })
                  .catch((e) => notify(errorText(e)))
              }
            >
              Unlink
            </button>
          </span>
        </div>
      ))}
      {mobile ? (
        mobileView === "list" || !draft ? (
          <main className="mobile-main">
            <AlphabetBar letter={letter} onLetter={setLetter} />
            <MobileList contacts={list} onSelect={select} footer={trashButton} />
            <button className="fab" onClick={onNew} aria-label="New contact">
              +
            </button>
          </main>
        ) : (
          <main className="mobile-detail">
            {mobileActionBar}
            {detail}
          </main>
        )
      ) : (
        <main className="panes">
          <section className="left-pane">
            <AlphabetBar letter={letter} onLetter={setLetter} />
            <ContactTable contacts={list} selectedId={isNew ? null : selectedId} onSelect={select} />
            <footer className="statusbar">
              <span className="statusbar-text">
                {list.length} of {vault.contact_count} contacts · {vault.name}
              </span>
              {trashButton}
            </footer>
          </section>
          <section className="right-pane">
            {actionBar}
            {detail}
          </section>
        </main>
      )}
      {toast && (
        <div className="toast" role="status">
          {toast}
        </div>
      )}
      {dialog === "new" && (
        <NewVaultDialog
          onClose={() => setDialog(null)}
          onCreated={(v) => {
            setDialog(null);
            props.onOpened(v);
          }}
        />
      )}
      {dialog === "manage" && (
        <Modal title="Manage Vaults" onClose={() => setDialog(null)} wide>
          {vaultManager}
        </Modal>
      )}
      {dialog === "import" && (
        <ImportDialog
          onClose={() => setDialog(null)}
          onImported={(v, s) => {
            setDialog(null);
            props.onOpened(v, s);
          }}
        />
      )}
      {dialog === "settings" && (
        <SettingsDialog
          vault={vault}
          updater={props.updater}
          lockSettings={lockSettings}
          onLockSettings={setLockSettings}
          onImport={() => setDialog("import")}
          onEmergencySheet={() => setDialog("sheet")}
          notify={notify}
          vaultsPane={
            <VaultManager
              known={knownVaults}
              reload={reloadVaults}
              openPath={vault.path}
              openVaultId={vault.vault_id}
              onSwitch={(p) => {
                setDialog(null);
                switchVault(p);
              }}
              onRenamedOpen={(v) => props.setVault(v)}
              onNew={startNewVault}
              onOpenExisting={openExistingAction}
              openVault={vault}
              showLinking={false}
            />
          }
          onVaultDeleted={() => {
            setDialog(null);
            props.onVaultDeleted();
          }}
          onVaultOpened={(v) => {
            setDialog(null);
            props.onOpened(v);
          }}
          onVaultUpdated={(v) => {
            props.setVault(v);
          }}
          initialTab={settingsTab}
          onClose={() => setDialog(null)}
          onSaved={() => {
            props.setVault({ ...vault, has_sync: true });
            setSyncState({ busy: false, text: "Not synced yet" });
          }}
          onInviteApplied={async (o) => {
            props.setVault(o.vault);
            if (o.report) {
              setSyncRejected(o.report.rejected);
              setLastSynced(Date.now());
              setSyncOffline(false);
              setSyncError("");
              setSyncState({ busy: false, text: "" });
              notify(`Connected & synced ${o.vault.contact_count} contact${o.vault.contact_count === 1 ? "" : "s"}.`);
              await refreshList();
            } else {
              setSyncOffline(true);
              setSyncError(o.sync_error ?? "");
              setSyncState({ busy: false, text: "Offline — will retry" });
            }
          }}
        />
      )}
      {dialog === "share" && saved && (
        <MoveDialog
          contact={saved}
          vaultId={saved.vault_id}
          onClose={() => setDialog(null)}
          onDone={async (result) => {
            setDialog(null);
            const name = result.target_vault_name || "the other vault";
            if (!result.moved) {
              // "Keep a copy" — linked-copy behaviour, this contact stays.
              if (result.source) {
                setSaved(result.source);
                setDraft(result.source);
              }
              await refreshList();
              notify(`Copied to "${name}".`);
              scheduleSync();
              return;
            }
            if (!result.source_removed) {
              // Target saved, but the source could not be deleted: it is still here.
              await refreshList();
              notify(`Saved in "${name}", but it could not be removed from this vault. Please delete it here.`);
              scheduleSync();
              return;
            }
            // Moved into a linked vault: the contact stays in this list under that vault's badge.
            try {
              const fresh = await backend.listContacts(query, letter === "All" ? null : letter);
              setList(fresh);
              const still = fresh.find(
                (x) =>
                  x.linked &&
                  x.vault_name === name &&
                  x.company === saved.company &&
                  x.last_name === saved.last_name &&
                  x.first_name === saved.first_name,
              );
              if (still) {
                const key = contactKey(still);
                setSelectedId(key);
                await load(key);
                notify(`Moved to "${name}". It stays in this list.`);
                scheduleSync();
                const info = await backend.vaultInfo();
                if (info) props.setVault(info);
                return;
              }
              // Moved into an unlinked vault: the contact is gone from this list. Pick the neighbour.
              const goneKey = contactKey(saved);
              const idx = list.findIndex((x) => contactKey(x) === goneKey);
              const neighbours = list.filter((x) => contactKey(x) !== goneKey);
              const next = idx >= 0 ? (neighbours[idx] ?? neighbours[idx - 1]) : undefined;
              setSelectedId(null);
              setSaved(null);
              setDraft(null);
              setScan(null);
              setMobileView("list");
              const pick = next && fresh.some((x) => contactKey(x) === contactKey(next)) ? contactKey(next) : fresh[0] ? contactKey(fresh[0]) : undefined;
              if (pick && !mobile) {
                setSelectedId(pick);
                await load(pick);
              }
            } catch (e) {
              notify(errorText(e));
            }
            const info = await backend.vaultInfo().catch(() => null);
            if (info) props.setVault(info);
            notify(`Moved to "${name}".`);
            scheduleSync();
          }}
        />
      )}
      {confirm && (
        <ConfirmDialog
          title={confirm.title}
          message={confirm.message}
          confirmLabel={confirm.confirmLabel}
          cancelLabel={confirm.cancelLabel}
          danger={confirm.danger}
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            setConfirm(null);
            confirm.onConfirm();
          }}
        />
      )}
      {dialog === "trash" && (
        <RecentlyDeleted
          onClose={() => setDialog(null)}
          askConfirm={setConfirm}
          onChanged={(m) => void onTrashChanged(m)}
          notify={notify}
        />
      )}
      {dialog === "sheet" && <EmergencySheet vault={vault} onClose={() => setDialog(null)} />}
      <SecretAuthPrompt />
    </div>
  );
}
