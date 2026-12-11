import { useEffect, useRef, useState } from "react";
import { backend, errorText } from "../api";
import type { ImportStats, QuickUnlockStatus, UpdateProgress, UpdateStatus, VaultFile, VaultInfo } from "../types";
import { updateProgressText } from "../hooks";
import { ImportDialog, JoinDialog, NewVaultDialog } from "./Dialogs";
import { ConnectVaultDialog } from "./Pairing";
import { useIsMobileApp } from "../hooks";

/** Vault paths that already had their automatic Face ID prompt this app session. */
const autoPrompted = new Set<string>();

/**
 * Button text for the device unlock: "Unlock with Face ID / Passcode" on iPhone,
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
  /** Newer signed desktop version found by the shared background check (desktop only). */
  update: UpdateStatus | null;
  installing: boolean;
  updateError: string;
  updateProgress: UpdateProgress | null;
  manualCheck: { busy: boolean; text: string } | null;
  onInstallUpdate: () => void;
  onDismissUpdate: () => void;
  onCheckForUpdate: () => void;
}) {
  const [vaults, setVaults] = useState<VaultFile[]>([]);
  const [path, setPath] = useState<string>("");
  const [pw, setPw] = useState("");
  const [pin, setPin] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [dialog, setDialog] = useState<"new" | "import" | "join" | "connect" | null>(null);
  const mobileApp = useIsMobileApp();
  const [quick, setQuick] = useState<QuickUnlockStatus | null>(null);
  const [usePassword, setUsePassword] = useState(false);
  const [remember, setRemember] = useState(false);
  const busyRef = useRef(false);
  const [appVersion, setAppVersion] = useState("");
  // Desktop only: iPhone builds update through TestFlight / the App Store.
  const showUpdates = !mobileApp;

  useEffect(() => {
    if (!showUpdates) return;
    backend.appVersion().then(setAppVersion).catch(() => {});
  }, [showUpdates]);

  const update = showUpdates ? props.update : null;

  const quickEnabled = !!quick?.supported && quick.enabled;
  const pinEnabled = !!quick?.supported && quick.pin_enabled;
  // iPhone: when a shortcut is set up, lead with it and tuck the master password away.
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

  // Offer Face ID (iPhone) or Touch ID / Apple Watch (Mac) once, automatically,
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

  useEffect(() => {
    backend
      .listVaults()
      .then((vs) => {
        setVaults(vs);
        setPath(props.preselect && vs.some((v) => v.path === props.preselect) ? props.preselect : (vs[0]?.path ?? ""));
      })
      .catch((e) => setErr(errorText(e)));
  }, [props.preselect]);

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
        {update && (
          <div className="lock-update" role="status" aria-live="polite">
            {!props.installing && (
              <button
                type="button"
                className="lock-update-close"
                onClick={props.onDismissUpdate}
                aria-label="Dismiss update"
                title="Later"
              >
                ×
              </button>
            )}
            <div className="lock-update-text">
              <strong>rContact v{update.version} is available</strong>
              <span className="muted">
                {update.current_version ? `v${update.current_version} → ` : ""}v{update.version}
              </span>
            </div>
            {props.updateError && !props.installing && (
              <p className="error lock-update-error">{/^(the )?update failed/i.test(props.updateError) ? props.updateError : `Update failed: ${props.updateError}`}</p>
            )}
            <div className="lock-update-actions">
              <button
                type="button"
                className="primary"
                onClick={props.onInstallUpdate}
                disabled={props.installing}
              >
                {props.installing
                  ? updateProgressText(props.updateProgress)
                  : props.updateError
                    ? "Retry Update & Restart"
                    : "Update & Restart"}
              </button>
              {!props.installing && (
                <button type="button" className="link muted-link" onClick={props.onDismissUpdate}>
                  Later
                </button>
              )}
            </div>
            {props.installing && (
              <p className="hint lock-update-hint">Keep rContact open — it restarts by itself, then you unlock once.</p>
            )}
          </div>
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
                <label className="field">
                  <span className="field-label">Master password</span>
                  <input
                    type="password"
                    autoFocus
                    value={pw}
                    autoComplete="current-password"
                    onChange={(e) => setPw(e.target.value)}
                  />
                </label>
                {(mobileApp || macAuth) && quick?.supported && !quick.enabled && (
                  <label className="chk secondary-chk remember-quick">
                    <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
                    <span>
                      Unlock with{" "}
                      {mobileApp
                        ? quick.biometric === "Passcode" || !quick.biometric
                          ? "the iPhone passcode"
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
              ? "No vaults on this iPhone yet. Tap Connect to Existing Vault and scan the QR code from your computer, or start a new vault."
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
            {props.manualCheck && !update && <span className="lock-version-msg"> — {props.manualCheck.text}</span>}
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
    </div>
  );
}
