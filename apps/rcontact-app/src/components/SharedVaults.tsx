import { useEffect, useState } from "react";
import { backend, errorText } from "../api";
import {
  linkedVaultStatus,
  linkedVaultStatusLabel,
  roleLabel,
  tokenServerLabel,
} from "../sharedVaultStatus";
import type { LinkTarget, VaultInfo } from "../types";
import { isMemberVault } from "../types";
import { Field } from "./Field";
import { SharingMembersPanel } from "./Sharing";

export function SharedVaultsPanel(props: {
  vault: VaultInfo;
  notify: (msg: string) => void;
  onVaultUpdated: (v: VaultInfo) => void;
  onMainWiped: () => void;
}) {
  const [linkTargets, setLinkTargets] = useState<LinkTarget[] | null>(null);
  const [linkPath, setLinkPath] = useState("");
  const [linkPw, setLinkPw] = useState("");
  const [relinkId, setRelinkId] = useState<string | null>(null);
  const [relinkPw, setRelinkPw] = useState("");
  const [openPanel, setOpenPanel] = useState<{ vaultId: string; kind: "members" | "invite" } | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const linked = props.vault.linked_vaults ?? [];
  const notices = props.vault.link_notices ?? [];
  const openIsOwner = (props.vault.sync_role ?? "owner") !== "member" && props.vault.has_sync;

  useEffect(() => {
    backend
      .linkTargets()
      .then((t) => {
        setLinkTargets(t);
        setLinkPath((cur) => (t.some((x) => x.path === cur) ? cur : t[0]?.path ?? ""));
      })
      .catch((e) => setErr(errorText(e)));
  }, [props.vault.vault_id, props.vault.linked_vaults]);

  const act = async (f: () => Promise<void>) => {
    setBusy(true);
    setErr("");
    try {
      await f();
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="shared-vaults">
      <h3>Linked shared vaults</h3>
      <p className="hint">
        Shared vaults keep their own master password and sync token. Your open vault unlocks them automatically on this
        device after the first link. Contacts from a linked vault appear in this vault&apos;s list.
      </p>

      {openIsOwner && (
        <article className="shared-vault-card">
          <div className="shared-vault-head">
            <div className="shared-vault-title">
              <b>{props.vault.name}</b>
              <span className="role-badge owner">Owner</span>
              <span className="status-badge unlocked">Unlocked</span>
            </div>
            <div className="shared-vault-token">This vault · sharing is managed here</div>
          </div>
          <div className="shared-vault-id">Vault ID {props.vault.vault_id}</div>
          <div className="shared-vault-actions">
            <button
              type="button"
              onClick={() =>
                setOpenPanel((cur) =>
                  cur?.vaultId === props.vault.vault_id && cur.kind === "members" ? null : { vaultId: props.vault.vault_id, kind: "members" },
                )
              }
            >
              Members
            </button>
            <button
              type="button"
              onClick={() =>
                setOpenPanel((cur) =>
                  cur?.vaultId === props.vault.vault_id && cur.kind === "invite" ? null : { vaultId: props.vault.vault_id, kind: "invite" },
                )
              }
            >
              Invite
            </button>
          </div>
          {openPanel?.vaultId === props.vault.vault_id && (
            <SharingMembersPanel
              vault={props.vault}
              vaultId={props.vault.vault_id}
              notify={props.notify}
              focus={openPanel.kind}
              onWiped={props.onMainWiped}
            />
          )}
        </article>
      )}

      {isMemberVault(props.vault.sync_role) && (
        <p className="hint">This is a shared member vault. Bulk export, backup, and moving contacts out are turned off.</p>
      )}

      {linked.length === 0 && <p className="muted">No shared vaults are linked to this vault yet.</p>}

      {linked.map((lv) => {
        const notice = notices.find((n) => n.target_vault_id === lv.vault_id);
        const status = linkedVaultStatus(lv, notice);
        const owner = lv.unlocked && (lv.sync_role ?? "owner") !== "member" && !!lv.has_sync;
        const count = lv.unlocked ? lv.contact_count : undefined;
        return (
          <article key={lv.vault_id} className="shared-vault-card">
            <div className="shared-vault-head">
              <div className="shared-vault-title">
                <b>{lv.name}</b>
                {lv.unlocked && <span className={`role-badge ${lv.sync_role === "member" ? "member" : "owner"}`}>{roleLabel(lv.sync_role)}</span>}
                <span className={`status-badge ${status}`}>{linkedVaultStatusLabel(status)}</span>
              </div>
              <div className="shared-vault-token">{tokenServerLabel(lv)}</div>
            </div>
            <div className="shared-vault-id">Vault ID {lv.vault_id}</div>
            {typeof count === "number" && (
              <div className="shared-vault-count">
                {count} contact{count === 1 ? "" : "s"} in this vault
              </div>
            )}
            {notice && <p className="banner warn">{notice.message}</p>}
            {status === "needs_reunlock" && !notice && (
              <p className="banner warn">This link needs the shared vault&apos;s master password again. Unlink and rejoin if the key changed.</p>
            )}
            <div className="shared-vault-actions">
              {owner && (
                <>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      setOpenPanel((cur) =>
                        cur?.vaultId === lv.vault_id && cur.kind === "members" ? null : { vaultId: lv.vault_id, kind: "members" },
                      )
                    }
                  >
                    Members
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      setOpenPanel((cur) =>
                        cur?.vaultId === lv.vault_id && cur.kind === "invite" ? null : { vaultId: lv.vault_id, kind: "invite" },
                      )
                    }
                  >
                    Invite
                  </button>
                </>
              )}
              {status !== "unlocked" && (
                <button type="button" disabled={busy} onClick={() => setRelinkId(lv.vault_id)}>
                  Re-enter password…
                </button>
              )}
              <button
                type="button"
                className="danger-outline"
                disabled={busy}
                onClick={() =>
                  void act(async () => {
                    const v = await backend.unlinkVault(lv.vault_id);
                    props.onVaultUpdated(v);
                    props.notify(`Unlinked ${lv.name}.`);
                  })
                }
              >
                Unlink
              </button>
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
                    props.onVaultUpdated(v);
                  });
                }}
              >
                <Field
                  label={`${lv.name} master password`}
                  type="password"
                  value={relinkPw}
                  onChange={setRelinkPw}
                  autoComplete="off"
                />
                <button className="primary" type="submit" disabled={busy || !relinkPw}>
                  Unlock linked vault
                </button>
                <button type="button" onClick={() => setRelinkId(null)}>
                  Cancel
                </button>
              </form>
            )}
            {openPanel?.vaultId === lv.vault_id && owner && (
              <SharingMembersPanel
                vault={{ ...props.vault, vault_id: lv.vault_id, name: lv.name, has_sync: true, sync_role: lv.sync_role }}
                vaultId={lv.vault_id}
                notify={props.notify}
                focus={openPanel.kind}
                onWiped={async () => {
                  const v = await backend.vaultInfo();
                  if (v) props.onVaultUpdated(v);
                }}
              />
            )}
          </article>
        );
      })}

      {linkTargets && linkTargets.length > 0 && (
        <form
          className="link-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (!linkPath || !linkPw) return;
            void act(async () => {
              const v = await backend.linkVault(linkPath, linkPw);
              setLinkPw("");
              props.onVaultUpdated(v);
            });
          }}
        >
          <label className="field">
            <span className="field-label">Link a vault already on this device</span>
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
      {err && <p className="error">{err}</p>}
    </div>
  );
}
