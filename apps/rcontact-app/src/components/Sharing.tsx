import { useEffect, useState } from "react";
import { backend, errorText } from "../api";
import type { CreatorConfigView, MintedInviteView, SharingView, VaultInfo } from "../types";
import { Field, TokenField } from "./Field";

function when(ms: number | null | undefined): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleString();
}

export function CreatorAndJoinPanel(props: {
  vault: VaultInfo;
  notify: (msg: string) => void;
  onCreated: (v: VaultInfo) => void;
  onJoined: (v: VaultInfo) => void;
}) {
  const [cfg, setCfg] = useState<CreatorConfigView | null>(null);
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [label, setLabel] = useState("");
  const [joinUrl, setJoinUrl] = useState("");
  const [joinCode, setJoinCode] = useState("");
  const [joinPw, setJoinPw] = useState("");
  const [joinName, setJoinName] = useState("");
  const [linkNow, setLinkNow] = useState(true);
  const [msg, setMsg] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [pane, setPane] = useState<"create" | "join" | null>(null);

  const reload = () =>
    backend.getCreatorConfig().then((c) => {
      setCfg(c);
      setUrl(c.server_url || "https://");
      if (!joinUrl) setJoinUrl(c.server_url || "https://");
    });

  useEffect(() => {
    void reload().catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const saveCreator = async () => {
    setErr("");
    setMsg("");
    try {
      const c = await backend.setCreatorConfig(url.trim(), token.replace(/\s+/g, ""));
      setCfg(c);
      setToken("");
      setMsg("Creator token saved on this device.");
    } catch (e) {
      setErr(errorText(e));
    }
  };

  const createShared = async () => {
    if (pw.length < 8) return setErr("Please use at least 8 characters.");
    if (pw !== pw2) return setErr("The two passwords don't match.");
    setBusy(true);
    setErr("");
    try {
      const v = await backend.createSharedVault(name.trim() || "Shared vault", pw, label.trim() || undefined);
      props.onCreated(v);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const joinShared = async () => {
    setBusy(true);
    setErr("");
    try {
      const v = await backend.joinSharedVault(
        joinUrl.trim(),
        joinCode.trim(),
        joinPw,
        joinName.trim() || "Shared vault",
        linkNow,
      );
      props.onJoined(v);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <h3>Create or join</h3>
      <p className="hint">
        A creator token lets this trusted device create a new shared vault on your sync server in one step.
        The token is stored on this device only and is never shown again.
      </p>
      <Field autoCorrect="off" label="Sync server address" value={url} onChange={setUrl} placeholder="https://sync.example.com" />
      <TokenField
        label={cfg?.has_token ? "Creator token (leave empty to keep current)" : "Creator token"}
        value={token}
        onChange={setToken}
      />
      <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
        <button onClick={() => void saveCreator()}>Save Creator Token</button>
        {cfg?.has_token && (
          <button
            onClick={() =>
              void backend.clearCreatorToken().then((c) => {
                setCfg(c);
                setMsg("Creator token removed from this device.");
              })
            }
          >
            Remove Creator Token
          </button>
        )}
      </div>
      <div className="modal-actions shared-create-join" style={{ justifyContent: "flex-start" }}>
        <button className="primary" type="button" onClick={() => setPane((p) => (p === "create" ? null : "create"))}>
          Create Shared Vault
        </button>
        <button type="button" onClick={() => setPane((p) => (p === "join" ? null : "join"))}>
          Join with Invite
        </button>
      </div>
      {pane === "create" && (
        <>
          <h4>Create shared vault on server</h4>
          {!cfg?.has_token && <p className="hint">Save a creator token above first, then you can create a shared vault on the server.</p>}
          {cfg?.has_token && (
            <>
              <Field spellCheck autoCorrect="on" label="Vault name" value={name} onChange={setName} />
              <Field autoCorrect="off" label="Optional label" value={label} onChange={setLabel} />
              <Field label="Master password" type="password" value={pw} onChange={setPw} autoComplete="new-password" />
              <Field label="Type it again" type="password" value={pw2} onChange={setPw2} autoComplete="new-password" />
              <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
                <button className="primary" disabled={busy} onClick={() => void createShared()}>
                  Create shared vault on server
                </button>
              </div>
            </>
          )}
        </>
      )}

      {pane === "join" && (
        <>
          <h4>Join a shared vault</h4>
          <p className="hint">Paste a member invite (`rvault-join:v1:…`) and the shared vault&apos;s master password.</p>
          <Field autoCorrect="off" label="Sync server address" value={joinUrl} onChange={setJoinUrl} />
          <Field autoCorrect="off" label="Member invite code" value={joinCode} onChange={setJoinCode} />
          <Field spellCheck autoCorrect="on" label="Name on this device" value={joinName} onChange={setJoinName} />
          <Field label="Shared vault master password" type="password" value={joinPw} onChange={setJoinPw} autoComplete="current-password" />
          <label className="chk">
            <input type="checkbox" checked={linkNow} onChange={(e) => setLinkNow(e.target.checked)} /> Link it into{" "}
            <strong>{props.vault.name}</strong> after joining
          </label>
          <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
            <button disabled={busy} onClick={() => void joinShared()}>
              Join shared vault
            </button>
          </div>
        </>
      )}
      {msg && <p className="ok">{msg}</p>}
      {err && <p className="error">{err}</p>}
    </>
  );
}

export function SharingMembersPanel(props: {
  vault: VaultInfo;
  vaultId?: string;
  notify: (msg: string) => void;
  onWiped: () => void;
  /** When opened from a card button, scroll the matching section into view. */
  focus?: "members" | "invite";
}) {
  const [view, setView] = useState<SharingView | null>(null);
  const [label, setLabel] = useState("");
  const [minted, setMinted] = useState<MintedInviteView | null>(null);
  const [err, setErr] = useState("");
  const [wipeStep, setWipeStep] = useState(0);
  const owner = (props.vault.sync_role ?? "owner") !== "member" && props.vault.has_sync;
  const vaultId = props.vaultId ?? props.vault.vault_id;

  const reload = () =>
    backend
      .listSharing(vaultId)
      .then(setView)
      .catch((e) => setErr(errorText(e)));

  useEffect(() => {
    if (owner) void reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [owner, vaultId]);

  if (!owner) return null;

  const mint = async () => {
    setErr("");
    try {
      const inv = await backend.mintMemberInvite(label.trim() || undefined, vaultId);
      setMinted(inv);
      setLabel("");
      await reload();
    } catch (e) {
      setErr(errorText(e));
    }
  };

  const copyCode = async () => {
    if (!minted) return;
    try {
      await backend.copySecret(minted.code, 60);
      props.notify("Invite code copied. It is shown only once.");
    } catch (e) {
      setErr(errorText(e));
    }
  };

  return (
    <>
      <h3>Sharing &amp; Members</h3>
      <p className="hint">Invite someone with a one-time code, or revoke a single member. Secrets are never listed.</p>
      <Field
        autoCorrect="off"
        label="Invite label (optional)"
        value={label}
        onChange={setLabel}
        autoFocus={props.focus === "invite"}
      />
      <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
        <button className="primary" onClick={() => void mint()}>
          Mint member invite
        </button>
      </div>
      {minted && (
        <div className="banner">
          <p>
            One-time invite{minted.label ? ` for ${minted.label}` : ""}: <code>{minted.code}</code>
          </p>
          <button onClick={() => void copyCode()}>Copy invite code</button>
        </div>
      )}
      {view && (
        <>
          <h4>Member tokens</h4>
          {view.tokens.filter((t) => !t.revoked_at).length === 0 && <p className="muted">No active tokens.</p>}
          <ul className="vault-list">
            {view.tokens
              .filter((t) => !t.revoked_at)
              .map((t) => (
                <li key={t.id}>
                  <div className="vault-row">
                    <div className="vault-main">
                      <b>{t.label || t.role}</b>
                      <div className="vault-when">
                        {t.role} · created {when(t.created_at)} · last used {when(t.last_used_at)}
                      </div>
                    </div>
                    {t.role === "member" && (
                      <button
                        className="danger-outline"
                        onClick={() => {
                          if (!window.confirm("Revoke this member? Their device will lose access and delete its local copy.")) return;
                          void backend
                            .revokeMemberToken(t.id, vaultId)
                            .then(setView)
                            .catch((e) => setErr(errorText(e)));
                        }}
                      >
                        Revoke
                      </button>
                    )}
                  </div>
                </li>
              ))}
          </ul>
          <h4>Pending invites</h4>
          {view.invites.filter((i) => !i.redeemed_at && !i.revoked_at).length === 0 && (
            <p className="muted">No pending invites.</p>
          )}
          <ul className="vault-list">
            {view.invites
              .filter((i) => !i.redeemed_at && !i.revoked_at)
              .map((i) => (
                <li key={i.id}>
                  <div className="vault-row">
                    <div className="vault-main">
                      <b>{i.label || "Invite"}</b>
                      <div className="vault-when">created {when(i.created_at)}</div>
                    </div>
                    <button
                      onClick={() =>
                        void backend
                          .revokeMemberInvite(i.id, vaultId)
                          .then(setView)
                          .catch((e) => setErr(errorText(e)))
                      }
                    >
                      Revoke invite
                    </button>
                  </div>
                </li>
              ))}
          </ul>
        </>
      )}
      <div className="danger-zone">
        <h4>Wipe shared vault for all clients</h4>
        <p className="hint">
          This deletes the vault on the server, revokes every token, and removes the local copy on every device that
          syncs it.
        </p>
        {wipeStep === 0 && (
          <button className="danger-outline" onClick={() => setWipeStep(1)}>
            Wipe shared vault…
          </button>
        )}
        {wipeStep === 1 && (
          <>
            <p className="error">This cannot be undone. Every client will delete its local copy.</p>
            <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
              <button onClick={() => setWipeStep(0)}>Cancel</button>
              <button className="danger-outline" onClick={() => setWipeStep(2)}>
                I understand, continue
              </button>
            </div>
          </>
        )}
        {wipeStep === 2 && (
          <>
            <p className="error">Wipe this shared vault for all clients now?</p>
            <div className="modal-actions" style={{ justifyContent: "flex-start" }}>
              <button onClick={() => setWipeStep(0)}>Cancel</button>
              <button
                className="danger-outline"
                onClick={() =>
                  void backend
                    .wipeSharedVault(vaultId)
                    .then(() => props.onWiped())
                    .catch((e) => setErr(errorText(e)))
                }
              >
                Wipe shared vault for all clients
              </button>
            </div>
          </>
        )}
      </div>
      {err && <p className="error">{err}</p>}
    </>
  );
}

export function JoinSharedDialog(props: { onClose: () => void; onJoined: (v: VaultInfo) => void }) {
  const [url, setUrl] = useState("https://");
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const submit = async () => {
    setBusy(true);
    setErr("");
    try {
      props.onJoined(await backend.joinSharedVault(url.trim(), code.trim(), pw, name.trim() || "Shared vault", false));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div>
      <p className="hint">Join with a member invite from the vault owner. The vault is stored in rContact&apos;s private folder.</p>
      <Field autoCorrect="off" label="Sync server address" value={url} onChange={setUrl} />
      <Field autoCorrect="off" label="Member invite code" value={code} onChange={setCode} />
      <Field spellCheck autoCorrect="on" label="Name on this device" value={name} onChange={setName} />
      <Field label="Shared vault master password" type="password" value={pw} onChange={setPw} autoComplete="current-password" />
      {err && <p className="error">{err}</p>}
      <div className="modal-actions">
        <button onClick={props.onClose}>Cancel</button>
        <button className="primary" disabled={busy} onClick={() => void submit()}>
          {busy ? "Joining…" : "Join shared vault"}
        </button>
      </div>
    </div>
  );
}
