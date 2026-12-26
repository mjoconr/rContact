// Several vaults: the toolbar vault menu and "Manage Vaults".
//
// Every vault is its own encrypted file. Switching saves nothing silently: unsaved edits are
// confirmed first, then the open vault locks and the lock screen asks for the chosen one (its
// own master password, Touch ID / Face ID or PIN). The app remembers the last opened vault in
// its vault list file and starts on it.
import { useCallback, useEffect, useState } from "react";
import { backend, errorText } from "../api";
import { useIsMobileApp } from "../hooks";
import type { KnownVaults, LinkTarget, VaultFile, VaultInfo } from "../types";
import { Field } from "./Field";
import { vaultMenu, vaultMenuAction } from "../vaultMenu";

/** Mobile wording: the sandbox folder is not a path the user can open. */
export const MOBILE_NEW_VAULTS_HINT =
  "New vaults are stored privately on this device. Each vault has its own master password, Face ID / Touch ID / PIN unlock, and sync settings.";

/** The vault list (including removed vaults) and which one to select first, reloadable after changes. */
export function useKnownVaults(): { known: KnownVaults | null; reload: () => Promise<KnownVaults | null> } {
  const [known, setKnown] = useState<KnownVaults | null>(null);
  const reload = useCallback(async () => {
    try {
      const k = await backend.knownVaults();
      setKnown(k);
      return k;
    } catch {
      return null;
    }
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { known, reload };
}

/** Computer only: choose a .vault file anywhere on disk and add it to the list (null when cancelled). */
export async function openExistingVault(): Promise<VaultFile | null> {
  const picked = await backend.pickVaultFile();
  if (!picked) return null;
  return backend.addExistingVault(picked);
}

/**
 * The toolbar vault menu (a native select, so macOS ticks the open vault): the vaults, a
 * separator, "＋ New Vault…", "📂 Open Existing Vault…" (computers only) and "Manage Vaults…".
 */
export function VaultSwitcher(p: {
  current: VaultInfo;
  vaults: VaultFile[];
  onSwitch: (path: string) => void;
  onNew: () => void;
  /** Leave out on iPhone / iPad / Android: there is no Open Existing Vault there. */
  onOpenExisting?: () => void;
  onManage: () => void;
}) {
  const menu = vaultMenu(p.vaults, p.current, !!p.onOpenExisting);
  return (
    <select
      className="vault-select"
      value={menu.value}
      aria-label="Vault"
      title={`Vault: ${p.current.name}`}
      onChange={(e) => {
        const a = vaultMenuAction(e.target.value, menu.value);
        if (a.kind === "switch") p.onSwitch(a.path);
        else if (a.kind === "new") p.onNew();
        else if (a.kind === "open") p.onOpenExisting?.();
        else if (a.kind === "manage") p.onManage();
      }}
    >
      {menu.options.map((o) => (
        <option key={o.value} value={o.value} disabled={o.disabled}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

function when(ms: number | null | undefined): string {
  if (!ms) return "Not opened on this device yet";
  return `Last opened ${new Date(ms).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}`;
}

/**
 * The vault list with Switch / Rename / Remove from List. Removing never deletes a file: a
 * vault in the app's folder is hidden (and can be shown again here), a file from elsewhere is
 * simply forgotten.
 */
export function VaultManager(p: {
  known: KnownVaults | null;
  reload: () => Promise<KnownVaults | null>;
  /** The vault that is unlocked now (null on the lock screen). */
  openPath: string | null;
  /** The open vault's id, so its entry is found whatever the path spelling. */
  openVaultId?: string | null;
  /** The vault selected on the lock screen, if any. */
  selectedPath?: string | null;
  onSwitch: (path: string) => void;
  /** The open vault was renamed (its new info). */
  onRenamedOpen?: (v: VaultInfo) => void;
  onNew?: () => void;
  onOpenExisting?: () => void;
  /** The unlocked vault, when linking is available (Manage Vaults; Settings → Shared has the card layout). */
  openVault?: VaultInfo | null;
  /** Settings → Vaults leaves linking to Settings → Shared. Manage Vaults keeps the form. */
  showLinking?: boolean;
  /** After link / unlink / re-unlock, so the contact list can refresh. */
  onLinked?: (v: VaultInfo) => void;
  /**
   * iPhone / Android app: hide sandbox file paths. Omit in the running app
   * (detected from platform_info). Tests pass true or false explicitly.
   */
  mobileApp?: boolean;
}) {
  const detectedMobileApp = useIsMobileApp();
  const mobileApp = p.mobileApp ?? detectedMobileApp;
  const [renaming, setRenaming] = useState<string | null>(null);
  const [label, setLabel] = useState("");
  const [confirmRemove, setConfirmRemove] = useState<string | null>(null);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [linkTargets, setLinkTargets] = useState<LinkTarget[] | null>(null);
  const [linkPath, setLinkPath] = useState("");
  const [linkPw, setLinkPw] = useState("");
  const [relinkId, setRelinkId] = useState<string | null>(null);
  const [relinkPw, setRelinkPw] = useState("");

  useEffect(() => {
    if (!p.openVault) {
      setLinkTargets(null);
      return;
    }
    backend
      .linkTargets()
      .then((t) => {
        setLinkTargets(t);
        setLinkPath((cur) => (t.some((x) => x.path === cur) ? cur : t[0]?.path ?? ""));
      })
      .catch((e) => setErr(errorText(e)));
  }, [p.openVault?.vault_id, p.openVault?.linked_vaults]);
  const all = p.known?.vaults ?? [];
  const visible = all.filter((v) => !v.hidden);
  const removed = all.filter((v) => v.hidden);
  const isOpenVault = (v: VaultFile) =>
    !!p.openPath && (v.path === p.openPath || (!!p.openVaultId && v.vault_id === p.openVaultId) || v.path === p.known?.open_path);

  const act = async (f: () => Promise<void>) => {
    setBusy(true);
    setErr("");
    try {
      await f();
      await p.reload();
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const saveRename = (v: VaultFile) =>
    act(async () => {
      const renamed = await backend.renameKnownVault(v.path, label);
      if (renamed) p.onRenamedOpen?.(renamed);
      setRenaming(null);
    });

  return (
    <div className="vault-manager">
      {visible.length === 0 && <p className="hint">No vaults on this device yet.</p>}
      <ul className="vault-list">
        {visible.map((v) => {
          const isOpen = isOpenVault(v);
          const isSel = !p.openPath && v.path === p.selectedPath;
          return (
            <li key={v.path} className={isOpen || isSel ? "current" : ""}>
              {renaming === v.path ? (
                <form
                  className="vault-rename"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void saveRename(v);
                  }}
                >
                  <input value={label} onChange={(e) => setLabel(e.target.value)} autoFocus aria-label="Vault name" spellCheck autoCorrect="on" />
                  <button className="primary" type="submit" disabled={busy || (isOpen && !label.trim())}>
                    Save
                  </button>
                  <button type="button" onClick={() => setRenaming(null)}>
                    Cancel
                  </button>
                  <p className="hint vault-rename-hint">
                    {isOpen
                      ? "Renames the vault itself. The new name syncs to your other devices."
                      : "Changes the name shown on this device only. Open the vault to rename it everywhere."}
                  </p>
                </form>
              ) : (
                <div className="vault-row">
                  <div className="vault-main">
                    <b>{v.label}</b>
                    {isOpen && <span className="vault-tag on">Open</span>}
                    {v.external && <span className="vault-tag">Outside the vault folder</span>}
                    {v.hide_path && <span className="vault-tag">Shared member vault</span>}
                    {!mobileApp && !v.hide_path && (
                      <div className="vault-path" title={v.path}>
                        {v.path}
                      </div>
                    )}
                    <div className="vault-when">{when(v.last_opened)}</div>
                  </div>
                  <div className="vault-actions">
                    {!isOpen && !isSel && (
                      <button className="primary" onClick={() => p.onSwitch(v.path)} disabled={busy}>
                        {p.openPath ? "Switch" : "Select"}
                      </button>
                    )}
                    <button
                      onClick={() => {
                        setRenaming(v.path);
                        setLabel(v.label);
                        setConfirmRemove(null);
                      }}
                      disabled={busy}
                      title={
                        isOpen
                          ? "Renames the vault itself (the new name syncs to your other devices)"
                          : "Changes the name shown on this device only"
                      }
                    >
                      Rename
                    </button>
                    {!isOpen && (
                      <button className="danger-outline" onClick={() => setConfirmRemove(v.path)} disabled={busy}>
                        Remove…
                      </button>
                    )}
                  </div>
                </div>
              )}
              {confirmRemove === v.path && (
                <div className="banner warn vault-confirm">
                  <span>
                    Remove <b>{v.label}</b> from this list?{" "}
                    {v.external
                      ? "The file stays where it is. You can add it again with Open Existing Vault…"
                      : "The vault file is not deleted. You can show it again below."}
                  </span>
                  <span className="vault-confirm-actions">
                    <button onClick={() => setConfirmRemove(null)}>Cancel</button>
                    <button
                      className="danger-outline"
                      onClick={() =>
                        void act(async () => {
                          await backend.forgetVault(v.path);
                          setConfirmRemove(null);
                        })
                      }
                    >
                      Remove from List
                    </button>
                  </span>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      {removed.length > 0 && (
        <>
          <h4 className="vault-hidden-head">Removed from the list</h4>
          <ul className="vault-list">
            {removed.map((v) => (
              <li key={v.path}>
                <div className="vault-row">
                  <div className="vault-main">
                    <span>{v.label}</span>
                    {!mobileApp && !v.hide_path && <div className="vault-path">{v.path}</div>}
                  </div>
                  <div className="vault-actions">
                    <button onClick={() => void act(() => backend.restoreVault(v.path))} disabled={busy}>
                      Show Again
                    </button>
                  </div>
                </div>
              </li>
            ))}
          </ul>
        </>
      )}
      {p.openVault && p.showLinking !== false && (
        <div className="linked-vaults">
          <h4>Linked shared vaults</h4>
          <p className="hint">
            Link another vault on this device, such as a Company Vault, so its contacts appear in this vault's list. Each
            vault keeps its own master password. The linked vault's key is stored encrypted inside this vault.
          </p>
          {(p.openVault.linked_vaults ?? []).length > 0 && (
            <ul className="vault-list">
              {(p.openVault.linked_vaults ?? []).map((lv) => (
                <li key={lv.vault_id}>
                  <div className="vault-row">
                    <div className="vault-main">
                      <b>{lv.name}</b>
                      <span className="vault-tag">{lv.unlocked ? "Shown in this list" : "Not unlocked"}</span>
                    </div>
                    <div className="vault-actions">
                      {!lv.unlocked && (
                        <button onClick={() => setRelinkId(lv.vault_id)} disabled={busy}>
                          Re-enter password…
                        </button>
                      )}
                      <button
                        className="danger-outline"
                        disabled={busy}
                        onClick={() =>
                          void act(async () => {
                            const v = await backend.unlinkVault(lv.vault_id);
                            p.onLinked?.(v);
                          })
                        }
                      >
                        Unlink
                      </button>
                    </div>
                  </div>
                  {relinkId === lv.vault_id && (
                    <form
                      className="vault-rename"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void act(async () => {
                          const v = await backend.relinkVault(lv.vault_id, relinkPw);
                          setRelinkId(null);
                          setRelinkPw("");
                          p.onLinked?.(v);
                        });
                      }}
                    >
                      <Field label={`${lv.name} master password`} type="password" value={relinkPw} onChange={setRelinkPw} autoComplete="off" />
                      <button className="primary" type="submit" disabled={busy || !relinkPw}>
                        Unlock linked vault
                      </button>
                      <button type="button" onClick={() => setRelinkId(null)}>
                        Cancel
                      </button>
                    </form>
                  )}
                </li>
              ))}
            </ul>
          )}
          {(p.openVault.link_notices ?? []).map((n) => (
            <p key={n.target_vault_id} className="banner warn">
              {n.message}
            </p>
          ))}
          {linkTargets && linkTargets.length === 0 && (p.openVault.linked_vaults ?? []).length === 0 && (
            <p className="muted">There is no other vault on this device to link yet.</p>
          )}
          {linkTargets && linkTargets.length > 0 && (
            <form
              className="link-form"
              onSubmit={(e) => {
                e.preventDefault();
                if (!linkPath || !linkPw) return;
                void act(async () => {
                  const v = await backend.linkVault(linkPath, linkPw);
                  setLinkPw("");
                  p.onLinked?.(v);
                });
              }}
            >
              <label className="field">
                <span className="field-label">Link a vault</span>
                <select value={linkPath} onChange={(e) => setLinkPath(e.target.value)} aria-label="Vault to link">
                  {linkTargets.map((t) => (
                    <option key={t.path} value={t.path}>
                      {t.label}
                    </option>
                  ))}
                </select>
              </label>
              <Field label="That vault's master password" type="password" value={linkPw} onChange={setLinkPw} autoComplete="off" />
              <button className="primary" type="submit" disabled={busy || !linkPath || !linkPw}>
                Link vault
              </button>
            </form>
          )}
        </div>
      )}
      {err && <p className="error">{err}</p>}
      {(p.onNew || p.onOpenExisting) && (
        <div className="vault-manager-actions">
          {p.onNew && <button onClick={p.onNew}>＋ New Vault…</button>}
          {p.onOpenExisting && <button onClick={p.onOpenExisting}>📂 Open Existing Vault…</button>}
        </div>
      )}
      {mobileApp && p.known && <p className="hint">{MOBILE_NEW_VAULTS_HINT}</p>}
      {!mobileApp && p.known?.folder && (
        <p className="hint">
          New vaults are created in <span className="mono">{p.known.folder}</span>. Each vault has its own master password, Touch
          ID / Face ID / PIN unlock and sync settings.
        </p>
      )}
    </div>
  );
}
