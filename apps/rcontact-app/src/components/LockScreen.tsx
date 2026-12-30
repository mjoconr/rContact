import { useEffect, useRef, useState } from "react";
import { migrateLastVault, pickInitialVault } from "../lastVault";
import { backend, errorText } from "../api";
import type { ImportStats, KnownVaults, QuickUnlockStatus, VaultFile, VaultInfo } from "../types";
import { ImportDialog, JoinDialog, NewVaultDialog } from "./Dialogs";
import { JoinSharedDialog } from "./Sharing";
import { PasswordInput } from "./Field";
import { Modal } from "./Modal";
import { ConnectVaultDialog } from "./Pairing";
import { openExistingVault, VaultManager } from "./Vaults";
import { useIsMobileApp } from "../hooks";

/** Vault paths that already had their automatic Face ID prompt this app session. */
const autoPrompted = new Set<string>();
/** The 1.0.5 "last vault" hand-over runs once per app session. */
let legacyChecked = false;

/**
 * Button text for the device unlock: "Unlock with Face ID / Passcode" on iPhone / iPad,
 * "Unlock with Touch ID" (or Apple Watch / Mac Password) on a Mac, and the
 * generic "Quick Unlock" for the Windows / Linux keychain.
 */
export function deviceUnlockLabel(biometric: string | null, mobile = true): string {
  if (!biometric) return "⚡ Quick Unlock";
  if (!mobile) return `🔐 Unlock with ${biometric}`;
  return biometric === "Passcode" ? "🔐 Unlock with Passcode" : `🔐 Unlock with ${biometric} / Passcode`;
}

export function LockScreen(props: {
  preselect: string | null;
  onUnlocked: (v: VaultInfo, importStats?: ImportStats) => void;
  /** Why the vault locked by itself (e.g. a new day started), shown above the form. */
  notice?: string;
  /** The update dialog itself lives in App; the lock screen only offers "Check for updates" (desktop). */
  installing: boolean;
  manualCheck: { busy: boolean; text: string } | null;
  onCheckForUpdate: () => void;
}) {
  const [known, setKnown] = useState<KnownVaults | null>(null);
  const [vaults, setVaults] = useState<VaultFile[]>([]);
  const [path, setPath] = useState<string>("");
  const [pw, setPw] = useState("");
  const [pin, setPin] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [dialog, setDialog] = useState<"new" | "import" | "join" | "join-shared" | "connect" | "manage" | null>(null);
  const mobileApp = useIsMobileApp();
  const [quick, setQuick] = useState<QuickUnlockStatus | null>(null);
  const [usePassword, setUsePassword] = useState(false);
  const [remember, setRemember] = useState(false);
  const busyRef = useRef(false);
  const [appVersion, setAppVersion] = useState("");
  // Desktop only: iPhone / iPad builds update through TestFlight / the App Store.
  const showUpdates = !mobileApp;

  useEffect(() => {
    if (!showUpdates) return;
    backend.appVersion().then(setAppVersion).catch(() => {});
  }, [showUpdates]);

  const quickEnabled = !!quick?.supported && quick.enabled;
  const pinEnabled = !!quick?.supported && quick.pin_enabled;
  // iPhone / iPad: when a shortcut is set up, lead with it and tuck the master password away.
  // Mac: the desktop reports "Touch ID" / "Apple Watch" / "Mac Password" for its system prompt.
  const macAuth = !mobileApp && !!quick?.supported && !!quick.biometric;
  const shortcutFirst = mobileApp && (quickEnabled || pinEnabled) && !usePassword;

  useEffect(() => {
    setQuick(null);
    setUsePassword(false);
    setPin("");
    if (!path) return;
    let alive = true;
    backend
      .quickUnlockStatus(path)
      .then((s) => alive && setQuick(s))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [path]);

  const run = async (f: () => Promise<VaultInfo>, onFail?: (e: unknown) => string) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setErr("");
    try {
      props.onUnlocked(await f());
    } catch (e) {
      setErr(onFail ? onFail(e) : errorText(e));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const quickUnlock = () =>
    run(
      () => backend.quickUnlockVault(path),
      (e) => `${errorText(e)} You can always unlock with the master password.`,
    );

  const pinUnlock = () =>
    run(async () => {
      try {
        return await backend.pinUnlockVault(path, pin);
      } finally {
        setPin("");
        // A wiped PIN (too many tries) changes what the screen should offer.
        backend.quickUnlockStatus(path).then(setQuick).catch(() => {});
      }
    });

  // Offer Face ID (iPhone / iPad) or Touch ID / Apple Watch (Mac) once, automatically,
  // when the lock screen opens. The password form stays usable underneath, and
  // a cancelled prompt just leaves the button to try again. A Mac without Touch
  // ID or Watch (password-only prompt) is never auto-prompted.
  useEffect(() => {
    const auto = mobileApp || quick?.biometric === "Touch ID" || quick?.biometric === "Apple Watch";
    if (!auto || !quickEnabled || !quick?.biometric || autoPrompted.has(path)) return;
    autoPrompted.add(path);
    quickUnlock();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mobileApp, quickEnabled, quick, path]);

  /** Reload the vault list and select `select`, else the vault asked for, else the last opened one. */
  const loadVaults = async (select: string | null) => {
    if (!legacyChecked) {
      legacyChecked = true;
      await migrateLastVault((p, id) => backend.adoptLegacyLastVault(p, id));
    }
    const k = await backend.knownVaults();
    const shown = k.vaults.filter((v) => !v.hidden);
    setKnown(k);
    setVaults(shown);
    // The vault asked for (after a lock or switch), else the last one opened, else the first.
    setPath(pickInitialVault(shown, select ?? props.preselect, k.last_path));
    return k;
  };

  useEffect(() => {
    loadVaults(null).catch((e) => setErr(errorText(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.preselect]);

  const addExisting = async () => {
    setErr("");
    try {
      const added = await openExistingVault();
      if (added) {
        await loadVaults(added.path);
        setDialog(null);
      }
    } catch (e) {
      setErr(errorText(e));
    }
  };
  const restoreBackup = async () => {
    setErr("");
    try {
      const added = await backend.restoreBackup();
      if (added) {
        await loadVaults(added.path);
        setDialog(null);
      }
    } catch (e) {
      setErr(errorText(e));
    }
  };

  const unlock = () => {
    if (!path) return;
    const typed = pw;
    const turnOnQuick = remember && !!quick?.supported && !quick.enabled;
    return run(async () => {
      const v = await backend.openVault(path, typed);
      setPw("");
      if (turnOnQuick) {
        // Best effort: a cancelled Face ID prompt just leaves it off (Settings can retry).
        await backend.setQuickUnlock(true, typed).catch(() => {});
      }
      return v;
    });
  };

  return (
    <div className="lock-screen">
      <div className="lock-card">
        {props.notice && (
          <p className="banner info lock-notice" role="status">
            {props.notice}
          </p>
        )}
        <div className="logo">
          <span className="logo-mark">☎</span>
          <div>
            <h1>rContact</h1>
            <p className="muted">Phone book &amp; password keeper</p>
          </div>
        </div>
        {backend.isMock && (
          <p className="banner info">Browser preview with made-up demo data. The demo password is <strong>demo</strong>.</p>
        )}
        {vaults.length > 0 ? (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (shortcutFirst) {
                if (pinEnabled && pin) pinUnlock();
              } else {
                unlock();
              }
            }}
          >
            <label className="field">
              <span className="field-label">Vault</span>
              <select value={path} onChange={(e) => setPath(e.target.value)}>
                {vaults.map((v) => (
                  <option key={v.path} value={v.path}>
                    {v.label}
                  </option>
                ))}
              </select>
            </label>
            {shortcutFirst && quickEnabled && (
              <button className="primary big quick-unlock" type="button" onClick={quickUnlock} disabled={busy}>
                {busy ? "Unlocking…" : deviceUnlockLabel(quick?.biometric ?? null, mobileApp)}
              </button>
            )}
            {pinEnabled && (shortcutFirst || !mobileApp) && (
              <div className="pin-unlock">
                <label className="field">
                  <span className="field-label">App PIN</span>
                  <input
                    type="password"
                    inputMode="numeric"
                    pattern="[0-9]*"
                    autoComplete="off"
                    maxLength={12}
                    className="pin-input"
                    value={pin}
                    onChange={(e) => setPin(e.target.value.replace(/\D+/g, ""))}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !shortcutFirst) {
                        e.preventDefault();
                        if (pin) pinUnlock();
                      }
                    }}
                  />
                </label>
                <button
                  className={`big quick-unlock${shortcutFirst && !quickEnabled ? " primary" : ""}`}
                  type="button"
                  onClick={pinUnlock}
                  disabled={busy || pin.length < 4}
                >
                  🔢 Unlock with PIN
                </button>
              </div>
            )}
            {shortcutFirst ? (
              <>
                {err && <p className="error">{err}</p>}
                <p className="import-link">
                  <button type="button" className="link muted-link" onClick={() => setUsePassword(true)}>
                    Use Master Password
                  </button>
                </p>
              </>
            ) : (
              <>
                <div className="field">
                  <label className="field-label" htmlFor="lock-master-password">
                    Master password
                  </label>
                  <PasswordInput
                    id="lock-master-password"
                    autoFocus
                    value={pw}
                    autoComplete="current-password"
                    resetKey={path}
                    onChange={setPw}
                  />
                </div>
                {(mobileApp || macAuth) && quick?.supported && !quick.enabled && (
                  <label className="chk secondary-chk remember-quick">
                    <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
                    <span>
                      Unlock with{" "}
                      {mobileApp
                        ? quick.biometric === "Passcode" || !quick.biometric
                          ? "the device passcode"
                          : `${quick.biometric} / Passcode`
                        : quick.biometric === "Touch ID"
                          ? "Touch ID / Apple Watch"
                          : quick.biometric}{" "}
                      next time
                    </span>
                  </label>
                )}
                {err && <p className="error">{err}</p>}
                <button className="primary big" type="submit" disabled={busy || !pw}>
                  {busy ? "Unlocking…" : "🔓 Unlock"}
                </button>
                {quickEnabled && (
                  <button className="big quick-unlock" type="button" onClick={quickUnlock} disabled={busy}>
                    {deviceUnlockLabel(quick?.biometric ?? null, mobileApp)}
                  </button>
                )}
              </>
            )}
          </form>
        ) : (
          <p className="muted">
            {mobileApp
              ? "No vaults on this device yet. Tap Connect to Existing Vault and scan the QR code from your computer, or start a new vault."
              : "No vaults yet. Import your METZ Phones database, connect to an existing synced vault, or start a new vault."}
          </p>
        )}
        <div className="lock-actions">
          <button className="primary" onClick={() => setDialog("new")}>
            + New Vault
          </button>
          <button className="primary" onClick={() => setDialog("connect")}>
            Connect to Existing Vault (QR / Setup Code)
          </button>
        </div>
        <p className="import-link">
          <button type="button" className="link muted-link" onClick={() => setDialog("join")}>
            Add a synced vault by typing the details…
          </button>
          {" · "}
          <button type="button" className="link muted-link" onClick={() => setDialog("join-shared")}>
            Join a shared vault with an invite…
          </button>
        </p>
        <p className="import-link">
          {!mobileApp && (
            <button type="button" className="link muted-link" onClick={() => void addExisting()}>
              Open an existing vault file…
            </button>
          )}
          {mobileApp && (
            <button type="button" className="link muted-link" onClick={() => void restoreBackup()}>
              Restore from backup file…
            </button>
          )}
          {(known?.vaults.length ?? 0) > 0 && (
            <>
              {" · "}
              <button type="button" className="link muted-link" onClick={() => setDialog("manage")}>
                Manage vaults…
              </button>
            </>
          )}
        </p>
        {!mobileApp && (
          <p className="import-link">
            Migrating from METZ Phones Pro?{" "}
            <button type="button" className="link muted-link" onClick={() => setDialog("import")}>
              Import a .MDB database…
            </button>
          </p>
        )}
        {showUpdates && (
          <p className="import-link lock-version">
            {appVersion ? `rContact v${appVersion}` : "rContact"}
            {" · "}
            <button
              type="button"
              className="link muted-link"
              onClick={props.onCheckForUpdate}
              disabled={!!props.manualCheck?.busy || props.installing}
            >
              Check for updates
            </button>
            {props.manualCheck && !props.manualCheck.busy && <span className="lock-version-msg"> — {props.manualCheck.text}</span>}
          </p>
        )}
      </div>
      {dialog === "new" && <NewVaultDialog onClose={() => setDialog(null)} onCreated={(v) => props.onUnlocked(v)} />}
      {dialog === "import" && <ImportDialog onClose={() => setDialog(null)} onImported={(v, s) => props.onUnlocked(v, s)} />}
      {dialog === "connect" && (
        <ConnectVaultDialog
          mode="new-device"
          onClose={() => setDialog(null)}
          onJoined={(v) => props.onUnlocked(v)}
          onManual={() => setDialog("join")}
        />
      )}
      {dialog === "join" && <JoinDialog onClose={() => setDialog(null)} onJoined={(v) => props.onUnlocked(v)} />}
      {dialog === "join-shared" && (
        <Modal title="Join a shared vault" onClose={() => setDialog(null)}>
          <JoinSharedDialog onClose={() => setDialog(null)} onJoined={(v) => props.onUnlocked(v)} />
        </Modal>
      )}
      {dialog === "manage" && (
        <Modal title="Manage Vaults" onClose={() => setDialog(null)} wide>
          <VaultManager
            known={known}
            reload={() => loadVaults(path || null)}
            openPath={null}
            selectedPath={path}
            onSwitch={(p) => {
              setPath(p);
              setDialog(null);
            }}
            onNew={() => setDialog("new")}
            onOpenExisting={mobileApp ? undefined : () => void addExisting()}
          />
        </Modal>
      )}
    </div>
  );
}
