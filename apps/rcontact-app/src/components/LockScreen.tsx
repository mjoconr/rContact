import { useEffect, useState } from "react";
import { backend, errorText } from "../api";
import type { ImportStats, VaultFile, VaultInfo } from "../types";
import { ImportDialog, JoinDialog, NewVaultDialog } from "./Dialogs";
import { useIsMobileApp } from "../hooks";

export function LockScreen(props: {
  preselect: string | null;
  onUnlocked: (v: VaultInfo, importStats?: ImportStats) => void;
}) {
  const [vaults, setVaults] = useState<VaultFile[]>([]);
  const [path, setPath] = useState<string>("");
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [dialog, setDialog] = useState<"new" | "import" | "join" | null>(null);
  const mobileApp = useIsMobileApp();
  const [quickEnabled, setQuickEnabled] = useState(false);

  useEffect(() => {
    setQuickEnabled(false);
    if (!path) return;
    let alive = true;
    backend
      .quickUnlockStatus(path)
      .then((s) => alive && setQuickEnabled(s.supported && s.enabled))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [path]);

  const quickUnlock = async () => {
    setBusy(true);
    setErr("");
    try {
      props.onUnlocked(await backend.quickUnlockVault(path));
    } catch (e) {
      setErr(`${errorText(e)} You can always unlock with the master password.`);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    backend
      .listVaults()
      .then((vs) => {
        setVaults(vs);
        setPath(props.preselect && vs.some((v) => v.path === props.preselect) ? props.preselect : (vs[0]?.path ?? ""));
      })
      .catch((e) => setErr(errorText(e)));
  }, [props.preselect]);

  const unlock = async () => {
    if (!path) return;
    setBusy(true);
    setErr("");
    try {
      const v = await backend.openVault(path, pw);
      setPw("");
      props.onUnlocked(v);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="lock-screen">
      <div className="lock-card">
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
              unlock();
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
            {err && <p className="error">{err}</p>}
            <button className="primary big" type="submit" disabled={busy || !pw}>
              {busy ? "Unlocking…" : "🔓 Unlock"}
            </button>
            {quickEnabled && (
              <button className="big quick-unlock" type="button" onClick={quickUnlock} disabled={busy}>
                ⚡ Quick Unlock
              </button>
            )}
          </form>
        ) : (
          <p className="muted">No vaults yet. Import your METZ Phones database or start a new vault.</p>
        )}
        <div className="lock-actions">
          <button className="primary" onClick={() => setDialog("new")}>
            + New Vault
          </button>
          <button className="primary" onClick={() => setDialog("join")}>
            Add Synced Vault
          </button>
        </div>
        {!mobileApp && (
          <p className="import-link">
            Migrating from METZ Phones Pro?{" "}
            <button type="button" className="link muted-link" onClick={() => setDialog("import")}>
              Import a .MDB database…
            </button>
          </p>
        )}
      </div>
      {dialog === "new" && <NewVaultDialog onClose={() => setDialog(null)} onCreated={(v) => props.onUnlocked(v)} />}
      {dialog === "import" && <ImportDialog onClose={() => setDialog(null)} onImported={(v, s) => props.onUnlocked(v, s)} />}
      {dialog === "join" && <JoinDialog onClose={() => setDialog(null)} onJoined={(v) => props.onUnlocked(v)} />}
    </div>
  );
}
