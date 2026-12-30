import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { backend, errorText } from "../api";
import type {
  Contact,
  ImportStats,
  InviteOutcome,
  LockMode,
  LockSettings,
  QuickUnlockStatus,
  SecretAuthStatus,
  ShareTarget,
  SyncConfigView,
  TransferResult,
  VaultInfo,
} from "../types";
import { Field, TokenField } from "./Field";
import { loadAddressLookupEnabled, saveAddressLookupEnabled } from "../addressLookup";
import { useIsMobileApp } from "../hooks";
import { Modal } from "./Modal";
import { DeleteVaultDialog } from "./DeleteVaultDialog";
import { ConnectVaultDialog, PairDeviceDialog, ScanOverlay } from "./Pairing";
import { CreatorAndJoinPanel } from "./Sharing";
import { SharedVaultsPanel } from "./SharedVaults";
import type { Updater } from "./UpdateDialog";
import { isMemberVault } from "../types";

function PasswordPair(props: { pw: string; pw2: string; setPw: (v: string) => void; setPw2: (v: string) => void }) {
  return (
    <>
      <Field label="Master password" type="password" value={props.pw} onChange={props.setPw} autoComplete="new-password" />
      <Field label="Type it again" type="password" value={props.pw2} onChange={props.setPw2} autoComplete="new-password" />
      <p className="hint">
        Use a phrase you will remember, e.g. <em>three random words + a number</em>. There is no way to recover a vault if
        this password is lost — write it down and keep it somewhere safe.
      </p>
    </>
  );
}

function pwProblem(pw: string, pw2: string): string | null {
  if (pw.length < 8) return "Please use at least 8 characters.";
  if (pw !== pw2) return "The two passwords don't match.";
  return null;
}

export function NewVaultDialog(props: { onClose: () => void; onCreated: (v: VaultInfo) => void }) {
  const [step, setStep] = useState<1 | 2>(1);
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const next = () => {
    if (!name.trim()) return setErr("Please give the vault a name.");
    setErr("");
    setStep(2);
  };
  const back = () => {
    setErr("");
    setStep(1);
  };
  const submit = async () => {
    if (busy) return;
    const p = !name.trim() ? "Please give the vault a name." : pwProblem(pw, pw2);
    if (p) return setErr(p);
    setBusy(true);
    setErr("");
    try {
      props.onCreated(await backend.createVault(name.trim(), pw));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title="New Vault" onClose={props.onClose}>
      {step === 1 ? (
        // Step 1 shows only the name: with no password field on screen, iOS keeps
        // the normal keyboard (predictive text) instead of treating it as a username.
        <form
          onSubmit={(e) => {
            e.preventDefault();
            next();
          }}
        >
          <Field
            spellCheck
            autoCorrect="on"
            label="Vault name"
            value={name}
            onChange={setName}
            placeholder="e.g. Family Phone Book"
            autoComplete="off"
            autoFocus
          />
          {err && <p className="error">{err}</p>}
          <div className="modal-actions">
            <button type="button" onClick={props.onClose}>
              Cancel
            </button>
            <button type="submit" className="primary">
              Next
            </button>
          </div>
        </form>
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <dl className="pair-summary">
            <dt>Vault</dt>
            <dd>
              <strong>{name.trim()}</strong>
            </dd>
          </dl>
          <PasswordPair pw={pw} pw2={pw2} setPw={setPw} setPw2={setPw2} />
          {err && <p className="error">{err}</p>}
          <div className="modal-actions">
            <button type="button" onClick={back} disabled={busy}>
              Back
            </button>
            <button type="submit" className="primary" disabled={busy}>
              {busy ? "Creating…" : "Create Vault"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}

export function ImportDialog(props: { onClose: () => void; onImported: (v: VaultInfo, s: ImportStats) => void }) {
  const [path, setPath] = useState("");
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const pick = async () => {
    try {
      const p = await backend.pickImportSource();
      if (p) {
        setPath(p);
        if (!name) setName(p.split(/[\\/]/).pop()!.replace(/\.mdb$/i, ""));
      }
    } catch (e) {
      setErr(errorText(e));
    }
  };
  const submit = async () => {
    const p = !path ? "Choose the .MDB file first." : !name.trim() ? "Please name the vault." : pwProblem(pw, pw2);
    if (p) return setErr(p);
    setBusy(true);
    setErr("");
    try {
      const out = await backend.importMdb(path, name.trim(), pw);
      props.onImported(out.vault, out.stats);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title="Import METZ Phones Pro database" onClose={props.onClose}>
      <p className="hint">
        Each <code>.MDB</code> becomes its own encrypted vault. Your original file is only read, never changed.
      </p>
      <div className="row">
        <Field autoCorrect="off" label="METZ database (.MDB)" value={path} onChange={setPath} placeholder="/path/to/contacts.MDB" wide />
        {!backend.isMock && <button onClick={pick}>Browse…</button>}
      </div>
      <Field spellCheck autoCorrect="on" label="Vault name" value={name} onChange={setName} />
      <PasswordPair pw={pw} pw2={pw2} setPw={setPw} setPw2={setPw2} />
      {err && <p className="error">{err}</p>}
      <div className="modal-actions">
        <button onClick={props.onClose}>Cancel</button>
        <button className="primary" disabled={busy} onClick={submit}>
          {busy ? "Importing… (this takes a moment)" : "Import"}
        </button>
      </div>
    </Modal>
  );
}

export function ImportResultDialog(props: { stats: ImportStats; onClose: () => void }) {
  const s = props.stats;
  return (
    <Modal title="Import finished" onClose={props.onClose}>
      <table className="stats">
        <tbody>
          <tr><td>Contacts</td><td>{s.contacts}</td></tr>
          <tr><td>Categories</td><td>{s.categories}</td></tr>
          <tr><td>Phone numbers</td><td>{s.phones}</td></tr>
          <tr><td>Email addresses</td><td>{s.emails}</td></tr>
          <tr><td>Extra addresses</td><td>{s.addresses}</td></tr>
          <tr><td>Web sites</td><td>{s.websites}</td></tr>
          <tr><td>Dates</td><td>{s.dates}</td></tr>
          <tr><td>Call log entries</td><td>{s.call_log_entries}</td></tr>
        </tbody>
      </table>
      {s.flagged_notes > 0 && (
        <p className="banner warn">
          🔑 {s.flagged_notes} contacts have notes that look like they contain passwords or PINs. They are marked with a key
          in the list — open one and use the <strong>Logins</strong> tab to move them into secure logins.
        </p>
      )}
      <div className="modal-actions">
        <button className="primary" onClick={props.onClose}>
          Done
        </button>
      </div>
    </Modal>
  );
}

export function JoinDialog(props: { onClose: () => void; onJoined: (v: VaultInfo) => void }) {
  const [url, setUrl] = useState("https://");
  const [token, setToken] = useState("");
  const [vaultId, setVaultId] = useState("");
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const submit = async () => {
    setBusy(true);
    setErr("");
    try {
      props.onJoined(await backend.joinVault(url.trim(), token.replace(/\s+/g, ""), vaultId.trim(), pw, name.trim() || "Synced vault"));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title="Add a synced vault to this device" onClose={props.onClose}>
      <p className="hint">Copy these from Settings → Sync on a device that already has the vault.</p>
      <Field autoCorrect="off" label="Sync server address" value={url} onChange={setUrl} />
      <TokenField label="Sync token" value={token} onChange={setToken} />
      <Field autoCorrect="off" label="Vault ID" value={vaultId} onChange={setVaultId} />
      <Field spellCheck autoCorrect="on" label="Name on this device" value={name} onChange={setName} />
      <Field label="Master password" type="password" value={pw} onChange={setPw} autoComplete="current-password" />
      {err && <p className="error">{err}</p>}
      <div className="modal-actions">
        <button onClick={props.onClose}>Cancel</button>
        <button className="primary" disabled={busy} onClick={submit}>
          {busy ? "Downloading…" : "Add Vault"}
        </button>
      </div>
    </Modal>
  );
}

/**
 * "Use an Invite Code": one pasted (or scanned) `rvault-invite:v1:…` code from
 * the sync server admin connects a never-synced vault and pushes everything.
 */
function InviteCard(props: { onApplied: (o: InviteOutcome) => void }) {
  const mobileApp = useIsMobileApp();
  const [code, setCode] = useState("");
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const cancelled = useRef(false);
  const [err, setErr] = useState("");
  const scan = async () => {
    setErr("");
    cancelled.current = false;
    setScanning(true);
    try {
      setCode(await backend.scanSetupQr());
    } catch (e) {
      if (!cancelled.current) setErr(errorText(e));
    } finally {
      setScanning(false);
    }
  };
  const cancelScan = () => {
    cancelled.current = true;
    setScanning(false);
    backend.cancelScan().catch(() => {});
  };
  const connect = async () => {
    setBusy(true);
    setErr("");
    try {
      const out = await backend.applySyncInvite(code.trim(), pw);
      setCode("");
      setPw("");
      props.onApplied(out);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="invite-card">
      <h4>Use an Invite Code</h4>
      <p className="hint">Paste an invite code from your sync server admin to connect this vault in one step.</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (code.trim() && pw && !busy) connect();
        }}
      >
        <Field
          autoCorrect="off"
          label="Invite code"
          value={code}
          onChange={setCode}
          placeholder="rvault-invite:v1:..."
          wide
          autoComplete="off"
        />
        <Field label="Master password (to connect this vault)" type="password" value={pw} onChange={setPw} autoComplete="current-password" />
        <p className="hint">
          Your master password never leaves this device. It is needed once to re-lock your contacts for the new sync vault.
        </p>
        {err && <p className="error">{err}</p>}
        <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
          <button className="primary" type="submit" disabled={busy || !code.trim() || !pw}>
            {busy ? "Connecting & syncing…" : "Connect & Sync"}
          </button>
          {mobileApp && (
            <button type="button" onClick={scan} disabled={busy || scanning}>
              📷 Scan QR
            </button>
          )}
        </div>
      </form>
      {scanning && (
        <ScanOverlay
          onCancel={cancelScan}
          title="Point the camera at the invite QR code."
          sub="Your sync server admin can show you one"
        />
      )}
    </div>
  );
}

export type SettingsTab = "general" | "sync" | "shared" | "security" | "backup" | "vaults" | "about";

export function SettingsDialog(props: {
  vault: VaultInfo;
  /** Shared desktop updater: "Check for Updates" opens the centered update dialog. */
  updater: Updater;
  lockSettings: LockSettings;
  onLockSettings: (s: LockSettings) => void;
  onClose: () => void;
  onSaved: () => void;
  /** The vault changed under us (an invite gave it a new vault id and turned sync on). */
  onInviteApplied: (o: InviteOutcome) => void;
  onImport: () => void;
  onEmergencySheet: () => void;
  notify: (msg: string) => void;
  /** The open vault was deleted from this device: go back to the lock screen. */
  onVaultDeleted: (name: string) => void;
  /** A new shared vault was created or joined and should become the open vault. */
  onVaultOpened?: (v: VaultInfo) => void;
  /** Vault info changed (for example after joining and linking a shared vault). */
  onVaultUpdated?: (v: VaultInfo) => void;
  /** The Vaults tab: the Manage Vaults list (switch / rename / remove, new / open existing). */
  vaultsPane?: ReactNode;
  /** Tab shown first (e.g. "sync" when opened from the top-bar sync icon). Defaults to General. */
  initialTab?: SettingsTab;
}) {
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [cfg, setCfg] = useState<SyncConfigView | null>(null);
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [msg, setMsg] = useState("");
  const [msgFrom, setMsgFrom] = useState<"sync" | "security">("sync");
  const [inviteMsg, setInviteMsg] = useState("");
  const [err, setErr] = useState("");
  const [oldPw, setOldPw] = useState("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const mobileApp = useIsMobileApp();
  const [appVersion, setAppVersion] = useState("");
  const [quick, setQuick] = useState<QuickUnlockStatus | null>(null);
  const [quickPw, setQuickPw] = useState("");
  const [quickMsg, setQuickMsgRaw] = useState<{ text: string; bad: boolean } | null>(null);
  const [pinMsg, setPinMsgRaw] = useState<{ text: string; bad: boolean } | null>(null);
  const setQuickMsg = (text: string, bad = false) => setQuickMsgRaw(text ? { text, bad } : null);
  const setPinMsg = (text: string, bad = false) => setPinMsgRaw(text ? { text, bad } : null);
  // The master password is re-checked (and typed again) for each shortcut, so the PIN has its own box.
  const [pinPw, setPinPw] = useState("");
  const [newPin, setNewPin] = useState("");
  const [newPin2, setNewPin2] = useState("");
  const [pairing, setPairing] = useState<"pair" | "connect" | null>(null);
  useEffect(() => {
    backend.quickUnlockStatus(null).then(setQuick).catch(() => setQuick(null));
  }, []);
  const [secretAuth, setSecretAuth] = useState<SecretAuthStatus | null>(null);
  const reloadSecretAuth = () =>
    backend
      .getSecretAuthStatus()
      .then(setSecretAuth)
      .catch(() => setSecretAuth(null));
  useEffect(() => {
    void reloadSecretAuth();
  }, []);
  const reloadQuick = () => {
    void reloadSecretAuth();
    return backend.quickUnlockStatus(null).then(setQuick).catch(() => setQuick(null));
  };
  const [lockMode, setLockMode] = useState<LockMode>(props.lockSettings.lock_mode);
  const [idleMinutes, setIdleMinutes] = useState(props.lockSettings.auto_lock_minutes);
  const [secretMinutes, setSecretMinutes] = useState(props.lockSettings.secret_unlock_minutes);
  const [lockMsg, setLockMsg] = useState("");
  const clampMinutes = (n: number, fallback: number) => Math.max(1, Math.min(240, Math.round(n || fallback)));
  const saveLock = async (patch: Partial<LockSettings>, okText: string) => {
    setLockMsg("");
    try {
      const stored = await backend.setLockSettings({ ...props.lockSettings, ...patch });
      props.onLockSettings(stored);
      setLockMode(stored.lock_mode);
      setIdleMinutes(stored.auto_lock_minutes);
      setSecretMinutes(stored.secret_unlock_minutes);
      setLockMsg(okText);
      void reloadSecretAuth();
    } catch (e) {
      setLockMsg(errorText(e));
    }
  };
  const secretAuthHint = !secretAuth
    ? ""
    : secretAuth.mode === "biometric"
      ? `Showing or copying a saved login password asks for ${secretAuth.label ?? "Face ID / Touch ID"} every time.`
      : secretAuth.mode === "pin"
        ? "Showing or copying a saved login password asks for this vault's app PIN every time."
        : "This device has no Face ID, Touch ID or app PIN for this vault, so showing or copying a saved login password asks for the master password, which then lasts for the time below.";
  // Mac: "Touch ID" / "Apple Watch" / "Mac Password" come from the system prompt.
  const macAuth = !mobileApp && !!quick?.biometric;
  const deviceName = quick?.biometric
    ? macAuth
      ? quick.biometric === "Touch ID"
        ? "Touch ID / Apple Watch"
        : quick.biometric
      : quick.biometric === "Passcode"
        ? "device passcode"
        : `${quick.biometric} / Passcode`
    : "Quick Unlock";
  // "Quick Unlock" already says "unlock" — don't write "Quick Unlock Unlock" / "Quick Unlock unlock".
  const endsInUnlock = /unlock$/i.test(deviceName);
  const unlockTitle = endsInUnlock ? deviceName : deviceName + " Unlock";
  const unlockSentence = endsInUnlock ? deviceName : deviceName + " unlock";
  const askMaster = (inputId: string, setMsg: (t: string, bad?: boolean) => void, why: string) => {
    setMsg("Enter your master password first — " + why, true);
    const el = document.getElementById(inputId);
    el?.scrollIntoView({ block: "center" });
    el?.focus();
  };
  const setQuickUnlock = async (enabled: boolean) => {
    setQuickMsg("");
    if (enabled && !quickPw) return askMaster("quick-unlock-master-pw", setQuickMsg, "it confirms it's you before the vault key is stored on this device.");
    try {
      await backend.setQuickUnlock(enabled, enabled ? quickPw : null);
      setQuickPw("");
      await reloadQuick();
      setQuickMsg(
        enabled ? unlockSentence + " is on for this vault on this device." : unlockSentence + " is off — the stored key was deleted.",
      );
    } catch (e) {
      setQuickMsg(errorText(e), true);
    }
  };
  const setAppPin = async (on: boolean) => {
    setPinMsg("");
    if (on) {
      if (!/^\d{4,12}$/.test(newPin)) return setPinMsg("The PIN must be 4–12 digits (6 or more is recommended).", true);
      if (newPin !== newPin2) return setPinMsg("The two PINs don't match.", true);
      if (!pinPw) return askMaster("app-pin-master-pw", setPinMsg, "it confirms it's you before the PIN is set.");
    }
    try {
      await backend.setUnlockPin(on ? pinPw : null, on ? newPin : null);
      setPinPw("");
      setNewPin("");
      setNewPin2("");
      await reloadQuick();
      setPinMsg(on ? "App PIN is set for this vault on this device." : "App PIN removed.");
    } catch (e) {
      setPinMsg(errorText(e), true);
    }
  };
  const exportBackup = async () => {
    try {
      const stamp = new Date().toISOString().slice(0, 10);
      const safe = props.vault.name.replace(/[^A-Za-z0-9_-]+/g, "_") || "vault";
      const dest = await backend.exportBackup(`${safe}-backup-${stamp}.vault`);
      if (!dest) return;
      props.notify(
        mobileApp
          ? "Encrypted backup saved. You can find it in Files or iCloud Drive."
          : `Encrypted backup saved to ${dest}`,
      );
    } catch (e) {
      props.notify(errorText(e) || "Could not save the encrypted backup.");
    }
  };
  const restoreBackup = async () => {
    try {
      const added = await backend.restoreBackup();
      if (!added) return;
      props.notify(`Backup restored as "${added.label}". Lock the vault, then open "${added.label}" with its master password.`);
    } catch (e) {
      props.notify(errorText(e) || "Could not restore the backup.");
    }
  };
  const exportContacts = async (format: "json" | "csv" | "vcard") => {
    try {
      const stamp = new Date().toISOString().slice(0, 10);
      const safe = props.vault.name.replace(/[^A-Za-z0-9_-]+/g, "_") || "vault";
      const ext = format === "vcard" ? "vcf" : format;
      const dest = await backend.exportContacts(format, `${safe}-export-${stamp}.${ext}`);
      if (!dest) return;
      props.notify(mobileApp ? "Contacts exported. You can find the file in Files or iCloud Drive." : `Contacts exported to ${dest}`);
    } catch (e) {
      props.notify(errorText(e) || "Could not export contacts.");
    }
  };
  useEffect(() => {
    backend.appVersion().then(setAppVersion).catch(() => {});
  }, []);
  const updateCheck = props.updater.manualCheck;
  useEffect(() => {
    backend.getSyncConfig().then((c) => {
      setCfg(c);
      setUrl(c?.server_url ?? "https://");
    });
  }, []);
  const reloadSync = () =>
    backend.getSyncConfig().then((c) => {
      setCfg(c);
      setUrl(c?.server_url ?? "https://");
      setToken("");
    });
  const saveSync = async () => {
    setMsgFrom("sync");
    setMsg("");
    setErr("");
    try {
      await backend.setSyncConfig(url.trim(), token.replace(/\s+/g, ""));
      await reloadSync();
      setMsg("Sync settings saved.");
      props.onSaved();
    } catch (e) {
      setErr(errorText(e));
    }
  };
  const changePw = async () => {
    const p = pwProblem(pw, pw2);
    setMsgFrom("security");
    if (p) {
      setMsg("");
      return setErr(p);
    }
    setMsg("");
    setErr("");
    try {
      await backend.changePassword(oldPw, pw);
      setMsg(
        quick?.enabled || quick?.pin_enabled
          ? `Master password changed. ${deviceName} and PIN unlock were turned off on this device — turn them on again under Security.`
          : "Master password changed.",
      );
      reloadQuick();
      setOldPw("");
      setPw("");
      setPw2("");
    } catch (e) {
      setErr(errorText(e));
    }
  };
  const [tab, setTab] = useState<SettingsTab>(props.initialTab ?? "general");
  const [addressLookup, setAddressLookup] = useState(loadAddressLookupEnabled);
  const tabs: [SettingsTab, string][] = [
    ["general", "General"],
    ["sync", "Sync"],
    ["shared", "Shared"],
    ["security", "Security"],
    ["backup", "Backup & Import"],
    ["vaults", "Vaults"],
    ["about", "About"],
  ];
  // Left/Right/Home/End move between tabs, like a standard tab list.
  const onTabKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const i = tabs.findIndex(([k]) => k === tab);
    let j = -1;
    if (e.key === "ArrowRight") j = (i + 1) % tabs.length;
    else if (e.key === "ArrowLeft") j = (i - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = tabs.length - 1;
    if (j < 0) return;
    e.preventDefault();
    setTab(tabs[j][0]);
    e.currentTarget.querySelectorAll<HTMLButtonElement>("[role=tab]")[j]?.focus();
  };
  return (
    <Modal title={`Settings — ${props.vault.name}`} onClose={props.onClose} wide>
      <div className="seg settings-tabs" role="tablist" aria-label="Settings sections" onKeyDown={onTabKey}>
        {tabs.map(([k, label]) => (
          <button
            key={k}
            type="button"
            role="tab"
            id={`settings-tab-${k}`}
            aria-selected={tab === k}
            aria-controls={`settings-pane-${k}`}
            tabIndex={tab === k ? 0 : -1}
            className={tab === k ? "active" : ""}
            onClick={() => setTab(k)}
          >
            {label}
          </button>
        ))}
      </div>

      {tab === "general" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-general" aria-labelledby="settings-tab-general">
          <h3>Vault lock &amp; saved passwords</h3>
          <p className="hint">
            The vault unlocks once and stays open until the app quits or a new day starts — or, if you prefer, until you have been away
            for a while. Saved login passwords are protected separately.
          </p>
          <div className="lock-mode" role="radiogroup" aria-label="When the vault locks">
            <label className="chk">
              <input
                type="radio"
                name="lock-mode"
                checked={lockMode === "daily"}
                onChange={() => {
                  setLockMode("daily");
                  void saveLock({ lock_mode: "daily" }, "The vault now locks on a new day or when the app restarts.");
                }}
              />{" "}
              Daily — lock on a new day or when the app restarts
            </label>
            <label className="chk">
              <input
                type="radio"
                name="lock-mode"
                checked={lockMode === "idle"}
                onChange={() => {
                  setLockMode("idle");
                  void saveLock(
                    { lock_mode: "idle", auto_lock_minutes: clampMinutes(idleMinutes, 10) },
                    "The vault now locks after the idle timeout.",
                  );
                }}
              />{" "}
              After being idle
            </label>
          </div>
          {lockMode === "idle" && (
            <label className="field">
              <span className="field-label">Lock after this many idle minutes (1–240)</span>
              <span className="lock-minutes">
                <input type="number" min={1} max={240} value={idleMinutes} onChange={(e) => setIdleMinutes(Number(e.target.value))} />
                <button
                  onClick={() =>
                    void saveLock({ lock_mode: "idle", auto_lock_minutes: clampMinutes(idleMinutes, 10) }, "Idle timeout saved.")
                  }
                >
                  Save
                </button>
              </span>
            </label>
          )}
          <label className="field">
            <span className="field-label">Saved passwords stay available after the master password for (minutes, 1–240)</span>
            <span className="lock-minutes">
              <input type="number" min={1} max={240} value={secretMinutes} onChange={(e) => setSecretMinutes(Number(e.target.value))} />
              <button
                onClick={() => void saveLock({ secret_unlock_minutes: clampMinutes(secretMinutes, 30) }, "Saved-password timeout saved.")}
              >
                Save
              </button>
            </span>
          </label>
          {secretAuthHint && <p className="hint">{secretAuthHint}</p>}
          {lockMsg && <p className="hint">{lockMsg}</p>}
          <h3>Address lookup</h3>
          <label className="chk">
            <input
              type="checkbox"
              checked={addressLookup}
              onChange={(e) => {
                setAddressLookup(e.target.checked);
                saveAddressLookupEnabled(e.target.checked);
              }}
            />{" "}
            Show the Look up button on addresses
          </label>
          <p className="hint">Clicking Look up sends only the address you search for to OpenStreetMap. Nothing is sent while you type.</p>
        </div>
      )}

      {tab === "sync" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-sync" aria-labelledby="settings-tab-sync">
          <h3>Sync</h3>
          <p className="hint">
            Everything is encrypted on this device before it is sent. The server only ever stores scrambled data.
          </p>
          {inviteMsg && <p className="ok">{inviteMsg}</p>}
          {!props.vault.has_sync && !cfg && (
            <>
              <InviteCard
                onApplied={(o) => {
                  props.onInviteApplied(o);
                  reloadSync();
                  const who = o.invite.label ? ` (${o.invite.label})` : "";
                  const n = o.vault.contact_count;
                  setInviteMsg(
                    o.report
                      ? `Connected to ${o.invite.server_url}${who} — pushed ${o.report.pushed > 0 ? n : 0} contact${n === 1 ? "" : "s"}. Vault ID updated.${o.report.rejected > 0 ? ` Warning: ${o.report.rejected} record(s) from the server could not be verified and were not applied.` : ""}`
                      : `Connected to ${o.invite.server_url}${who}, but the first sync didn't finish: ${o.sync_error ?? "unknown error"} It will retry automatically.`,
                  );
                }}
              />
              <div className="or-divider">Or configure manually</div>
            </>
          )}
          <Field autoCorrect="off" label="Sync server address" value={url} onChange={setUrl} placeholder="https://sync.example.com" />
          <TokenField
            label={cfg?.has_token ? "Sync token (leave empty to keep current)" : "Sync token"}
            value={token}
            onChange={setToken}
          />
          <Field autoCorrect="off" label="Vault ID (needed to add this vault on another device)" value={props.vault.vault_id} />
          <div className="modal-actions">
            <button className="primary" onClick={saveSync}>
              Save Sync Settings
            </button>
          </div>
          <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
            <button onClick={() => setPairing("pair")} disabled={!cfg?.has_token}>
              📱 Pair iPhone / iPad (QR Code)
            </button>
            <button onClick={() => setPairing("connect")}>
              {mobileApp ? "📷 Scan or Paste Setup Code" : "Paste Setup Code"}
            </button>
          </div>
          {!cfg?.has_token && <p className="hint">Save the sync server address and token first, then you can pair another device.</p>}
          {pairing === "pair" && <PairDeviceDialog onClose={() => setPairing(null)} notify={props.notify} />}
          {pairing === "connect" && (
            <ConnectVaultDialog
              mode="existing"
              onClose={() => setPairing(null)}
              onApplied={() => {
                setPairing(null);
                reloadSync().then(() => {
              setMsgFrom("sync");
              setMsg("Sync settings updated from the setup code.");
            });
                props.onSaved();
              }}
            />
          )}
          {msgFrom === "sync" && msg && <p className="ok">{msg}</p>}
          {msgFrom === "sync" && err && <p className="error">{err}</p>}
        </div>
      )}

      {tab === "shared" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-shared" aria-labelledby="settings-tab-shared">
          <SharedVaultsPanel
            vault={props.vault}
            notify={props.notify}
            onVaultUpdated={(v) => props.onVaultUpdated?.(v)}
            onMainWiped={() => {
              props.onVaultDeleted(props.vault.name);
            }}
          />
          <CreatorAndJoinPanel
            vault={props.vault}
            notify={props.notify}
            onCreated={(v) => {
              props.onVaultOpened?.(v);
              props.onClose();
            }}
            onJoined={(v) => {
              props.onVaultUpdated?.(v);
              props.notify("Shared vault joined.");
            }}
          />
        </div>
      )}

      {tab === "security" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-security" aria-labelledby="settings-tab-security">
          <h3>Change master password</h3>
          <Field label="Current password" type="password" value={oldPw} onChange={setOldPw} autoComplete="current-password" />
          <PasswordPair pw={pw} pw2={pw2} setPw={setPw} setPw2={setPw2} />
          <div className="modal-actions">
            <button onClick={changePw}>Change Password</button>
          </div>
          {msgFrom === "security" && msg && <p className="ok">{msg}</p>}
          {msgFrom === "security" && err && <p className="error">{err}</p>}
          {quick?.supported && (
            <>
              <h3>
                {mobileApp
                  ? "Security — Face ID & PIN"
                  : macAuth && quick?.biometric !== "Mac Password"
                    ? "Touch ID & PIN"
                    : "Quick Unlock"}
              </h3>
              <p className="hint">
                {mobileApp
                  ? `Open this vault without typing the master password. The vault key is kept in this device's Keychain (this device only — never iCloud or backups) and is only released after ${deviceName}. Your master password still works and is needed after a password change.`
                  : macAuth
                    ? `Open this vault without typing the master password. The vault key is kept in the macOS Keychain and is only released after ${deviceName === "Touch ID / Apple Watch" ? "Touch ID or your Apple Watch (double-click its side button)" : deviceName}, or your Mac login password as the fallback. Your master password still works and is needed after a password change.`
                    : "Open this vault on this device without typing the master password. The vault key is kept in your system's keychain (macOS Keychain, Windows Credential Manager or the Linux Secret Service). Anyone who can log in to this computer account could open the vault — only turn this on for a device you alone use."}
              </p>
              <div className="security-sub">
                <strong>{mobileApp || macAuth ? "Unlock with " + deviceName : "Quick Unlock"}</strong> — {quick.enabled ? "On" : "Off"}
              </div>
              {!quick.enabled && (
                <Field
                  id="quick-unlock-master-pw"
                  label="Master password (to turn this on)"
                  type="password"
                  value={quickPw}
                  onChange={setQuickPw}
                  autoComplete="current-password"
                />
              )}
              <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
                {quick.enabled ? (
                  <button onClick={() => setQuickUnlock(false)}>Turn {unlockTitle} Off</button>
                ) : (
                  <button onClick={() => setQuickUnlock(true)}>Turn {unlockTitle} On</button>
                )}
              </div>
              {quickMsg && <p className={quickMsg.bad ? "error" : "hint"}>{quickMsg.text}</p>}
              <div className="security-sub">
                <strong>App PIN</strong> — {quick.pin_enabled ? "Set" : "Off"}
              </div>
              <p className="hint">
                An optional 4–12 digit PIN just for rContact. Five wrong PINs turn it off and the master password is needed.
              </p>
              {quick.pin_enabled ? (
                <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
                  <button onClick={() => setAppPin(false)}>Remove App PIN</button>
                </div>
              ) : (
                <>
                  <Field
                    id="app-pin-master-pw"
                    label="Master password (to set the PIN)"
                    type="password"
                    value={pinPw}
                    onChange={setPinPw}
                    autoComplete="current-password"
                  />
                  <label className="field">
                    <span className="field-label">New PIN</span>
                    <input
                      type="password"
                      inputMode="numeric"
                      pattern="[0-9]*"
                      autoComplete="off"
                      maxLength={12}
                      className="pin-input"
                      value={newPin}
                      onChange={(e) => setNewPin(e.target.value.replace(/\D+/g, ""))}
                    />
                  </label>
                  <label className="field">
                    <span className="field-label">Repeat PIN</span>
                    <input
                      type="password"
                      inputMode="numeric"
                      pattern="[0-9]*"
                      autoComplete="off"
                      maxLength={12}
                      className="pin-input"
                      value={newPin2}
                      onChange={(e) => setNewPin2(e.target.value.replace(/\D+/g, ""))}
                    />
                  </label>
                  <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
                    <button onClick={() => setAppPin(true)}>
                      Set App PIN
                    </button>
                  </div>
                </>
              )}
              {pinMsg && <p className={pinMsg.bad ? "error" : "hint"}>{pinMsg.text}</p>}
            </>
          )}
        </div>
      )}

      {tab === "backup" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-backup" aria-labelledby="settings-tab-backup">
          <h3>Backup &amp; recovery</h3>
          <p className="hint">
            The backup is a copy of the encrypted vault file — it opens with the same master password.{" "}
            {mobileApp
              ? "Save it to Files or iCloud Drive. The emergency sheet holds everything except the password, which you write by hand."
              : "Keep it on a USB stick or another computer. The emergency sheet holds everything except the password, which you write by hand."}
          </p>
          <div className="modal-actions wrap" style={{ justifyContent: "flex-start" }}>
            {!isMemberVault(props.vault.sync_role) && (
              <button onClick={() => void exportBackup()} disabled={backend.isMock}>
                💾 Export Encrypted Backup
              </button>
            )}
            <button onClick={() => void restoreBackup()} disabled={backend.isMock}>
              Restore Encrypted Backup…
            </button>
            {!isMemberVault(props.vault.sync_role) && (
              <>
                <button
                  onClick={() => void exportContacts("json")}
                  disabled={backend.isMock}
                >
                  Export JSON
                </button>
                <button
                  onClick={() => void exportContacts("csv")}
                  disabled={backend.isMock}
                >
                  Export CSV
                </button>
                <button
                  onClick={() => void exportContacts("vcard")}
                  disabled={backend.isMock}
                >
                  Export vCard
                </button>
              </>
            )}
            <button onClick={props.onEmergencySheet}>🖨 Print Emergency Sheet</button>
          </div>
          {isMemberVault(props.vault.sync_role) && (
            <p className="hint">Backup and bulk export are turned off for a shared member vault.</p>
          )}
          {mobileApp ? (
            <>
              <h3>Restore</h3>
              <p className="hint">
                Choose a <code>.vault</code> backup from Files or iCloud Drive. rContact copies it onto this device. Open it
                with the same master password.
              </p>
            </>
          ) : (
            <>
              <h3>Import</h3>
              <p className="hint">
                Moving over from METZ Phones Pro? Import a <code>.MDB</code> database into a new, separate vault. Your original
                file is only read, never changed.
              </p>
              <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
                <button onClick={props.onImport}>Import .MDB database…</button>
              </div>
            </>
          )}
        </div>
      )}

      {tab === "vaults" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-vaults" aria-labelledby="settings-tab-vaults">
          <h3>Vaults on this device</h3>
          {props.vaultsPane}
          <div className="danger-zone">
            <h3>Danger Zone</h3>
            <p className="hint">
              Delete <b>{props.vault.name}</b> (the open vault) from this device: its encrypted file and its Touch ID / Face ID / PIN
              unlock. You will be asked to confirm three times, including your master password. If the vault is synced, the copy on the
              server and on your other devices is not touched.
            </p>
            <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
              <button type="button" className="danger-outline" onClick={() => setDeleteOpen(true)}>
                Delete Vault from This Device…
              </button>
            </div>
          </div>
        </div>
      )}

      {tab === "about" && (
        <div className="settings-pane" role="tabpanel" id="settings-pane-about" aria-labelledby="settings-tab-about">
          <h3>About &amp; updates</h3>
          <p className="hint">
            rContact {appVersion ? `v${appVersion}` : ""} — updates are downloaded from GitHub Releases and checked against a
            signature before they are installed.
          </p>
          {mobileApp && <p className="hint">Updates for the iPhone and iPad app come through TestFlight / the App Store.</p>}
          {!mobileApp && (
            <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
              <button onClick={props.updater.checkNow} disabled={!!updateCheck?.busy || props.updater.installing}>
                {updateCheck?.busy ? "Checking…" : "Check for Updates"}
              </button>
            </div>
          )}
          {!mobileApp && updateCheck && !updateCheck.busy && <p className="hint">{updateCheck.text}</p>}
        </div>
      )}

      {deleteOpen && (
        <DeleteVaultDialog vault={props.vault} onClose={() => setDeleteOpen(false)} onDeleted={props.onVaultDeleted} />
      )}
    </Modal>
  );
}

/**
 * "Move…" → **Move to another vault** (default) with an optional
 * "Keep a copy in this vault" (the older linked-copy / share behaviour).
 */
export function MoveDialog(props: {
  contact: Contact;
  vaultId?: string;
  onClose: () => void;
  onDone: (result: TransferResult) => void;
}) {
  const [targets, setTargets] = useState<ShareTarget[] | null>(null);
  const [path, setPath] = useState("");
  const [pw, setPw] = useState("");
  const [includeNotes, setIncludeNotes] = useState(false);
  const [includeLogins, setIncludeLogins] = useState(false);
  const [keepCopy, setKeepCopy] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const c = props.contact;
  const links = c.shared_links ?? [];
  useEffect(() => {
    backend
      .shareTargets()
      .then((t) => {
        setTargets(t);
        if (t.length > 0) setPath(t[0].path);
      })
      .catch((e) => setErr(errorText(e)));
  }, []);
  const target = targets?.find((t) => t.path === path);
  const hasNotes = !!(c.note1.trim() || c.note2.trim());
  const hasLogins = c.credentials.length > 0;
  const leftBehind: string[] = [];
  if (hasNotes && !includeNotes) leftBehind.push("Notes");
  if (hasLogins && !includeLogins) leftBehind.push("Logins");
  const showWarning = !keepCopy && leftBehind.length > 0;
  const verb = keepCopy ? "Copy" : "Move";
  const go = async () => {
    if (!target) return;
    if (target.needs_password && !pw)
      return setErr(`Please enter the master password of the vault you are ${keepCopy ? "copying" : "moving"} into.`);
    setBusy(true);
    setErr("");
    try {
      const result = await backend.shareContact(c.id, target.path, pw || null, includeNotes, includeLogins, keepCopy, props.vaultId);
      props.onDone(result);
    } catch (e) {
      setErr(errorText(e));
      setBusy(false);
    }
  };
  return (
    <Modal title="Move to another vault" onClose={props.onClose}>
      <p className="hint">
        Moves this contact into another vault (for example a shared company vault), so there is one place to keep it up to
        date. It is encrypted with that vault's own password — this vault's key is never shared.
      </p>
      {links.length > 0 && (
        <ul className="share-links">
          {links.map((l) => (
            <li key={l.target_vault_id}>
              Already has a copy in <strong>{l.target_vault_name || "another vault"}</strong> (
              {new Date(l.shared_at).toLocaleString()}) — that copy will be updated instead of adding another.
            </li>
          ))}
        </ul>
      )}
      {targets && targets.length === 0 && (
        <p className="muted">There is no other vault to move into yet. Create one with + New Vault.</p>
      )}
      {targets && targets.length > 0 && (
        <>
          <label className="field">
            <span className="field-label">Move to vault</span>
            <select value={path} onChange={(e) => setPath(e.target.value)}>
              {targets.map((t) => (
                <option key={t.path} value={t.path}>
                  {t.label}
                </option>
              ))}
            </select>
          </label>
          {target?.needs_password && (
            <Field label="That vault's master password" type="password" value={pw} onChange={setPw} autoComplete="off" />
          )}
          <label className="chk big-chk">
            <input type="checkbox" checked={includeNotes} onChange={(e) => setIncludeNotes(e.target.checked)} /> Include Notes
            <span className="muted"> — off by default; notes often hold private passwords</span>
          </label>
          <label className="chk big-chk">
            <input type="checkbox" checked={includeLogins} onChange={(e) => setIncludeLogins(e.target.checked)} /> Include Logins
            <span className="muted"> — off by default; copies usernames &amp; passwords</span>
          </label>
          {showWarning && (
            <p className="move-warning" role="alert">
              ⚠ This contact has {leftBehind.join(" and ")} that {leftBehind.length > 1 ? "are" : "is"} unchecked and won't be
              moved. Tick them to include them, or tick 'Keep a copy here' to keep them private in this vault.
            </p>
          )}
          <label className="chk secondary-chk">
            <input type="checkbox" checked={keepCopy} onChange={(e) => setKeepCopy(e.target.checked)} /> Keep a copy in this vault
            <span className="muted"> — keeps this contact here too and links the two copies</span>
          </label>
        </>
      )}
      {err && <p className="error">{err}</p>}
      <div className="modal-actions">
        <button onClick={props.onClose}>Cancel</button>
        <button className="primary" onClick={go} disabled={busy || !target}>
          {busy ? `${keepCopy ? "Copying" : "Moving"}…` : `${verb} Contact`}
        </button>
      </div>
    </Modal>
  );
}

/**
 * Printable emergency sheet. Contains how to recover the vault, but never the
 * master password or any vault contents — there are blank lines to write the
 * password by hand.
 */
export function EmergencySheet(props: { vault: VaultInfo; onClose: () => void }) {
  const [serverUrl, setServerUrl] = useState<string | null>(null);
  useEffect(() => {
    backend
      .getSyncConfig()
      .then((c) => setServerUrl(c?.server_url ?? null))
      .catch(() => setServerUrl(null));
  }, []);
  useEffect(() => {
    document.body.classList.add("printing-sheet");
    return () => document.body.classList.remove("printing-sheet");
  }, []);
  return (
    <div className="sheet-overlay">
      <div className="sheet-toolbar no-print">
        <button
          className="primary"
          onClick={() => {
            try {
              window.print();
            } catch {
              /* iOS may ignore print; the sheet is still on screen to screenshot or AirPrint from Share */
            }
          }}
        >
          🖨 Print
        </button>
        <button onClick={props.onClose}>Close</button>
      </div>
      <article className="emergency-sheet">
        <h1>rContact — Emergency Sheet</h1>
        <p className="sheet-sub">Keep this page somewhere safe, such as a home safe or with your will.</p>
        <table>
          <tbody>
            <tr>
              <th>Vault name</th>
              <td>{props.vault.name}</td>
            </tr>
            <tr>
              <th>Vault ID</th>
              <td className="mono">{props.vault.vault_id}</td>
            </tr>
            <tr>
              <th>Sync server</th>
              <td className="mono">{serverUrl || "Not configured (vault lives only on this device and its backups)"}</td>
            </tr>
            <tr>
              <th>Printed</th>
              <td>{new Date().toLocaleDateString()}</td>
            </tr>
          </tbody>
        </table>
        <h2>Master password (write by hand)</h2>
        <div className="write-lines">
          <span />
          <span />
          <span />
        </div>
        <h2>How to get back in</h2>
        <ol>
          <li>Install rContact from github.com/mjoconr/rContact/releases on a computer or phone.</li>
          <li>
            If you have a backup file (<em>.vault</em>): copy it into rContact's vault folder (see the README), open rContact
            and unlock it with the master password above.
          </li>
          <li>
            If the vault is synced: choose <strong>Add Synced Vault</strong>, enter the sync server address above, the sync
            token from whoever runs the server, the Vault ID above, and the master password.
          </li>
          <li>
            There is <strong>no password reset</strong>. Without the master password nobody — including the author — can
            open this vault.
          </li>
        </ol>
        <h2>Notes</h2>
        <div className="write-lines">
          <span />
          <span />
        </div>
      </article>
    </div>
  );
}
