import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { backend, errorText } from "../api";
import type {
  Contact,
  CredentialEntry,
  CredentialSuggestion,
  NoteScan,
  PasswordHistoryEntry,
  PasswordOptions,
  TotpCode,
} from "../types";
import { DEFAULT_PASSWORD_OPTIONS, isMaskedPassword, newCredential } from "../types";
import { withSecretAuth } from "../secretAuth";
import { ConfirmDialog } from "./ConfirmDialog";

const CLEAR_SECS = 30;
/** A revealed saved password is hidden again after this long. */
const REVEAL_MS = 30_000;

function PasswordOptionsPanel(props: { onUse: (pw: string) => void; notify: (msg: string) => void }) {
  const [opts, setOpts] = useState<PasswordOptions>(loadOptions);
  const [preview, setPreview] = useState("");
  const set = (patch: Partial<PasswordOptions>) => setOpts((o) => ({ ...o, ...patch }));
  const regenerate = useCallback(async () => {
    try {
      setPreview(await backend.generatePasswordWith(opts));
    } catch (e) {
      props.notify(errorText(e));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [opts]);
  useEffect(() => {
    regenerate();
    try {
      localStorage.setItem(OPTIONS_KEY, JSON.stringify(opts));
    } catch {
      /* storage may be unavailable */
    }
  }, [opts, regenerate]);
  const toggle = (key: "uppercase" | "lowercase" | "numbers" | "symbols" | "avoid_ambiguous", label: string) => (
    <label className="chk">
      <input type="checkbox" checked={opts[key]} onChange={(e) => set({ [key]: e.target.checked })} /> {label}
    </label>
  );
  return (
    <div className="pw-options">
      <div className="seg">
        <button className={opts.mode === "random" ? "on" : ""} onClick={() => set({ mode: "random" })}>
          Random
        </button>
        <button className={opts.mode === "passphrase" ? "on" : ""} onClick={() => set({ mode: "passphrase" })}>
          Passphrase
        </button>
      </div>
      {opts.mode === "random" ? (
        <>
          <label className="slider">
            Length <strong>{opts.length}</strong>
            <input type="range" min={8} max={64} value={opts.length} onChange={(e) => set({ length: Number(e.target.value) })} />
          </label>
          <div className="chk-row">
            {toggle("uppercase", "Upper")}
            {toggle("lowercase", "Lower")}
            {toggle("numbers", "Numbers")}
            {toggle("symbols", "Symbols")}
            {toggle("avoid_ambiguous", "Avoid look-alikes")}
          </div>
        </>
      ) : (
        <>
          <label className="slider">
            Words <strong>{opts.word_count}</strong>
            <input type="range" min={3} max={8} value={opts.word_count} onChange={(e) => set({ word_count: Number(e.target.value) })} />
          </label>
          <div className="chk-row">
            <label className="chk">
              Separator{" "}
              <select value={opts.separator} onChange={(e) => set({ separator: e.target.value })}>
                <option value="-">- (hyphen)</option>
                <option value=".">. (dot)</option>
                <option value="_">_ (underscore)</option>
                <option value=" ">space</option>
                <option value="">none</option>
              </select>
            </label>
            <label className="chk">
              <input type="checkbox" checked={opts.capitalize} onChange={(e) => set({ capitalize: e.target.checked })} /> Capitalise
            </label>
            <label className="chk">
              <input type="checkbox" checked={opts.include_number} onChange={(e) => set({ include_number: e.target.checked })} /> Add a number
            </label>
          </div>
        </>
      )}
      <div className="big-row">
        <code className="pw-preview">{preview}</code>
        <button onClick={regenerate} title="Try another">
          ↻
        </button>
        <button className="primary" disabled={!preview} onClick={() => props.onUse(preview)}>
          Use Password
        </button>
      </div>
    </div>
  );
}

const OPTIONS_KEY = "rcontact.passwordOptions";

function loadOptions(): PasswordOptions {
  try {
    const raw = localStorage.getItem(OPTIONS_KEY);
    if (raw) return { ...DEFAULT_PASSWORD_OPTIONS, ...JSON.parse(raw) };
  } catch {
    /* ignore */
  }
  return { ...DEFAULT_PASSWORD_OPTIONS };
}

/**
 * Previous passwords, newest first. Saved values arrive masked: Show / Copy fetch them from
 * Rust after Face ID / Touch ID / PIN / master-password confirmation.
 */
function PasswordHistory(props: {
  history: PasswordHistoryEntry[];
  contactId: string | null;
  vaultId?: string | null;
  loginId: string;
  copy: (text: string, what: string) => void;
  notify: (msg: string) => void;
}) {
  const [shown, setShown] = useState<Record<number, string>>({});
  const rows = [...props.history].map((h, i) => ({ h, i })).reverse(); // newest first
  const toggle = async (h: PasswordHistoryEntry, i: number) => {
    if (i in shown) {
      setShown(({ [i]: _gone, ...rest }) => rest);
      return;
    }
    try {
      let value = h.password;
      if (isMaskedPassword(h.password)) {
        if (!props.contactId) return;
        const cid = props.contactId;
        const v = await withSecretAuth(props.loginId, "show", () => backend.revealLoginPassword(cid, props.loginId, i, props.vaultId));
        if (v === null) return;
        value = v;
      }
      setShown((s) => ({ ...s, [i]: value }));
      window.setTimeout(() => setShown(({ [i]: _gone, ...rest }) => rest), REVEAL_MS);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  const copy = async (h: PasswordHistoryEntry, i: number) => {
    if (!isMaskedPassword(h.password)) return props.copy(h.password, "Password");
    if (!props.contactId) return;
    const cid = props.contactId;
    try {
      const done = await withSecretAuth(props.loginId, "copy", () => backend.copyLoginPassword(cid, props.loginId, i, CLEAR_SECS, props.vaultId));
      if (done !== null) props.notify(`Password copied — clipboard clears in ${CLEAR_SECS} seconds`);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  return (
    <ul className="pw-history">
      {rows.map(({ h, i }) => (
        <li key={i}>
          <span className="muted">{h.changed_at ? new Date(h.changed_at).toLocaleString() : "Unknown date"}</span>
          <code>{i in shown ? shown[i] : "••••••••"}</code>
          <button onClick={() => void toggle(h, i)}>{i in shown ? "Hide" : "Show"}</button>
          <button onClick={() => void copy(h, i)}>Copy</button>
        </li>
      ))}
    </ul>
  );
}

function TotpPanel(props: {
  secret: string;
  setSecret: (s: string) => void;
  copy: (text: string, what: string) => void;
}) {
  const [code, setCode] = useState<TotpCode | null>(null);
  const [err, setErr] = useState("");
  const [showSecret, setShowSecret] = useState(!props.secret);
  useEffect(() => {
    if (!props.secret.trim()) {
      setCode(null);
      setErr("");
      return;
    }
    let alive = true;
    const tick = async () => {
      try {
        const c = await backend.totpCode(props.secret);
        if (alive) {
          setCode(c);
          setErr("");
        }
      } catch (e) {
        if (alive) {
          setCode(null);
          setErr(errorText(e));
        }
      }
    };
    tick();
    const t = window.setInterval(tick, 1000);
    return () => {
      alive = false;
      window.clearInterval(t);
    };
  }, [props.secret]);
  const pretty = code ? (code.code.length === 6 ? `${code.code.slice(0, 3)} ${code.code.slice(3)}` : code.code) : "––– –––";
  return (
    <div className="totp">
      <label className="big-field">
        <span>2FA secret (Base32 key or otpauth:// link)</span>
        <div className="big-row">
          <input
            type={showSecret ? "text" : "password"}
            value={props.secret}
            placeholder="e.g. JBSW Y3DP EHPK 3PXP"
            onChange={(e) => props.setSecret(e.target.value)}
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            autoComplete="off"
          />
          <button className="big-btn" onClick={() => setShowSecret(!showSecret)}>
            {showSecret ? "🙈 Hide" : "👁 Show"}
          </button>
        </div>
      </label>
      {err && props.secret.trim() && <p className="error">{err}</p>}
      {code && (
        <div className="totp-code">
          <span className="code" aria-live="polite">
            {pretty}
          </span>
          <span className="countdown" title="Seconds until the code changes">
            <span className="bar" style={{ width: `${(code.seconds_remaining / code.period) * 100}%` }} />
            <span className="secs">{code.seconds_remaining}s</span>
          </span>
          <button className="big-btn primary" onClick={() => props.copy(code.code, "Code")}>
            Copy Code
          </button>
        </div>
      )}
    </div>
  );
}

type LoginAsk = { title: string; message: ReactNode; confirmLabel: string; run: () => void };

const REPLACE_PASSWORD_ASK = {
  title: "Replace password?",
  message: "Replace the current password with a new one?",
  confirmLabel: "Replace",
};

function LoginCard(props: {
  cred: CredentialEntry;
  /** Id of the saved contact (null while it is new): stored passwords are fetched from it. */
  contactId: string | null;
  vaultId?: string | null;
  onChange: (c: CredentialEntry) => void;
  onRemove: () => void;
  notify: (msg: string) => void;
}) {
  const [show, setShow] = useState(false);
  /** The stored password after Show (the draft keeps the mask, so nothing looks edited). */
  const [revealed, setRevealed] = useState<string | null>(null);
  const hideTimer = useRef<number>(0);
  useEffect(() => () => window.clearTimeout(hideTimer.current), []);
  const [showOptions, setShowOptions] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const c = props.cred;
  const [totpOn, setTotpOn] = useState(!!c.totp_secret);
  const [ask, setAsk] = useState<LoginAsk | null>(null);
  const set = (patch: Partial<CredentialEntry>) => props.onChange({ ...c, ...patch, updated_at: Date.now() });
  /** The password is saved and hidden: the draft holds only the stand-in. */
  const hidden = isMaskedPassword(c.password);
  const hidePassword = () => {
    window.clearTimeout(hideTimer.current);
    setShow(false);
    setRevealed(null);
  };
  const toggleShow = async () => {
    if (show) return hidePassword();
    if (!hidden) return setShow(true);
    if (!props.contactId) return;
    const cid = props.contactId;
    try {
      const v = await withSecretAuth(c.id, "show", () => backend.revealLoginPassword(cid, c.id, null, props.vaultId));
      if (v === null) return;
      setRevealed(v);
      setShow(true);
      window.clearTimeout(hideTimer.current);
      hideTimer.current = window.setTimeout(hidePassword, REVEAL_MS);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  const copyPassword = async () => {
    if (!hidden) return copy(c.password, "Password");
    if (revealed !== null) return copy(revealed, "Password");
    if (!props.contactId) return;
    const cid = props.contactId;
    try {
      const done = await withSecretAuth(c.id, "copy", () => backend.copyLoginPassword(cid, c.id, null, CLEAR_SECS, props.vaultId));
      if (done !== null) props.notify(`Password copied — clipboard clears in ${CLEAR_SECS} seconds`);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  const copy = async (text: string, what: string) => {
    if (!text) return;
    try {
      await backend.copySecret(text, CLEAR_SECS);
      props.notify(what === "Username" ? `${what} copied` : `${what} copied — clipboard clears in ${CLEAR_SECS} seconds`);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  const usePassword = (pw: string) => {
    const apply = () => {
      set({ password: pw });
      setRevealed(null);
      setShow(true);
    };
    if (c.password) setAsk({ ...REPLACE_PASSWORD_ASK, run: apply });
    else apply();
  };
  const generate = async () => {
    if (c.password) {
      setAsk({ ...REPLACE_PASSWORD_ASK, run: () => void doGenerate() });
      return;
    }
    await doGenerate();
  };
  const doGenerate = async () => {
    try {
      set({ password: await backend.generatePasswordWith(loadOptions()) });
      setRevealed(null);
      setShow(true);
    } catch (e) {
      props.notify(errorText(e));
    }
  };
  const toggleTotp = () => {
    if (totpOn) {
      if (c.totp_secret) {
        setAsk({
          title: "Turn off 2FA codes?",
          message: "Turn off 2FA codes for this login? The saved 2FA secret will be removed when you Save.",
          confirmLabel: "Turn off 2FA",
          run: () => {
            set({ totp_secret: "" });
            setTotpOn(false);
          },
        });
        return;
      }
      setTotpOn(false);
    } else {
      setTotpOn(true);
    }
  };
  const history = c.password_history ?? [];
  return (
    <div className="login-card">
      <div className="login-head">
        <input
          className="login-label"
          value={c.label}
          placeholder="What is this login for? (e.g. MyGov)"
          onChange={(e) => set({ label: e.target.value })}
          spellCheck
          autoCorrect="on"
        />
        <button className="icon-btn danger" onClick={props.onRemove} aria-label="Remove login" title="Remove login">
          🗑
        </button>
      </div>
      <label className="big-field">
        <span>Website</span>
        <div className="big-row">
          <input value={c.url} placeholder="https://" onChange={(e) => set({ url: e.target.value })} spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
          />
          <button
            type="button"
            className="big-btn"
            disabled={!c.url.trim()}
            onClick={async () => {
              try {
                await backend.openUrl(c.url);
              } catch (e) {
                props.notify(errorText(e));
              }
            }}
          >
            🌐 Open
          </button>
        </div>
      </label>
      <label className="big-field">
        <span>Username</span>
        <div className="big-row">
          <input value={c.username} onChange={(e) => set({ username: e.target.value })} spellCheck={false} autoComplete="off" autoCorrect="off" autoCapitalize="off" />
          <button className="big-btn" onClick={() => copy(c.username, "Username")}>
            Copy Username
          </button>
        </div>
      </label>
      <label className="big-field">
        <span>Password</span>
        <div className="big-row">
          <input
            className="password-input"
            type={show ? "text" : "password"}
            value={hidden ? (show && revealed !== null ? revealed : "") : c.password}
            placeholder={hidden ? "•••••••• saved — Show to see it, or type to replace" : undefined}
            onChange={(e) => {
              // Typing over a hidden password replaces it (or edits the revealed value).
              setRevealed(null);
              set({ password: e.target.value });
            }}
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            autoComplete="new-password"
          />
          <button className="big-btn" onClick={() => void toggleShow()}>
            {show ? "🙈 Hide" : "👁 Show"}
          </button>
          <button className="big-btn primary" onClick={() => void copyPassword()} disabled={!c.password}>
            Copy Password
          </button>
        </div>
      </label>
      <div className="login-foot">
        <button onClick={generate}>🎲 Generate Password</button>
        <button className={showOptions ? "on" : ""} onClick={() => setShowOptions(!showOptions)} aria-expanded={showOptions}>
          ⚙ Options
        </button>
        {history.length > 0 && (
          <button className={showHistory ? "on" : ""} onClick={() => setShowHistory(!showHistory)} aria-expanded={showHistory}>
            History ({history.length})
          </button>
        )}
        <button className={totpOn ? "on" : ""} onClick={toggleTotp} aria-pressed={totpOn}>
          2FA Code ({totpOn ? "On" : "Off"})
        </button>
        <input className="login-notes" value={c.notes} placeholder="Notes (optional)" onChange={(e) => set({ notes: e.target.value })} spellCheck autoCorrect="on" />
      </div>
      {showOptions && <PasswordOptionsPanel onUse={usePassword} notify={props.notify} />}
      {showHistory && history.length > 0 && (
        <PasswordHistory history={history} contactId={props.contactId} vaultId={props.vaultId} loginId={c.id} copy={copy} notify={props.notify} />
      )}
      {totpOn && <TotpPanel secret={c.totp_secret ?? ""} setSecret={(s) => set({ totp_secret: s })} copy={copy} />}
      {ask && (
        <ConfirmDialog
          title={ask.title}
          message={ask.message}
          confirmLabel={ask.confirmLabel}
          danger
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            setAsk(null);
            ask.run();
          }}
        />
      )}
    </div>
  );
}

function SuggestionBanner(props: {
  scan: NoteScan;
  onExtract: (s: CredentialSuggestion) => void;
  busy: boolean;
}) {
  return (
    <div className="banner warn">
      <strong>🔑 Found what looks like a password in the notes.</strong>
      <p>
        Move it into a secure login below. In the note, only the password is replaced with{" "}
        <code>[moved to Login: …]</code>; the website, username and the rest of the note stay as they are.
      </p>
      {props.scan.suggestions.map((s, i) => (
        <div className="suggestion" key={i}>
          <span>
            <strong>{s.label}</strong>
            {s.username && <> · user <code>{s.username}</code></>} · {s.is_pin ? "PIN" : "password"} <code>••••••</code>{" "}
            <span className="muted">({s.source_field === "note1" ? "Note 1" : "Note 2"})</span>
          </span>
          <button className="primary" disabled={props.busy} onClick={() => props.onExtract(s)}>
            Move into a Login
          </button>
        </div>
      ))}
    </div>
  );
}

function MovedSecretsBanner(props: { count: number; onClean: () => void; busy: boolean }) {
  const n = props.count;
  return (
    <div className="banner warn">
      <strong>
        🔑 {n} password{n === 1 ? " is" : "s are"} already saved as a Login but still in the notes.
      </strong>
      <p>
        An earlier version copied {n === 1 ? "it" : "them"} without touching the note. Replace{" "}
        {n === 1 ? "it" : "each one"} with <code>[moved to Login: …]</code>; the rest of the note stays as it is.
      </p>
      <button className="primary" disabled={props.busy} onClick={props.onClean}>
        Remove {n} already-moved password{n === 1 ? "" : "s"} from notes
      </button>
    </div>
  );
}

export function LoginsTab(props: {
  draft: Contact;
  setDraft: (c: Contact) => void;
  scan: NoteScan | null;
  isNew: boolean;
  dirty: boolean;
  onExtract: (s: CredentialSuggestion) => Promise<void>;
  onCleanMoved: () => Promise<void>;
  notify: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [removeIndex, setRemoveIndex] = useState<number | null>(null);
  const { draft, setDraft } = props;
  const update = (i: number, c: CredentialEntry) =>
    setDraft({ ...draft, credentials: draft.credentials.map((x, j) => (j === i ? c : x)) });
  const extract = async (s: CredentialSuggestion) => {
    if (props.dirty) {
      props.notify("Please Save your changes first.");
      return;
    }
    setBusy(true);
    try {
      await props.onExtract(s);
    } finally {
      setBusy(false);
    }
  };
  const cleanMoved = async () => {
    if (props.dirty) {
      props.notify("Please Save your changes first.");
      return;
    }
    setBusy(true);
    try {
      await props.onCleanMoved();
    } finally {
      setBusy(false);
    }
  };
  const alreadyMoved = props.scan?.already_moved ?? 0;
  return (
    <div className="logins">
      {props.scan?.flagged && !props.isNew && <SuggestionBanner scan={props.scan} onExtract={extract} busy={busy} />}
      {alreadyMoved > 0 && !props.isNew && (
        <MovedSecretsBanner count={alreadyMoved} onClean={cleanMoved} busy={busy} />
      )}
      {draft.credentials.length === 0 && <p className="muted">No logins saved for this contact yet.</p>}
      {draft.credentials.map((c, i) => (
        <LoginCard
          key={c.id}
          cred={c}
          contactId={props.isNew ? null : draft.id}
          vaultId={draft.vault_id}
          onChange={(nc) => update(i, nc)}
          onRemove={() => setRemoveIndex(i)}
          notify={props.notify}
        />
      ))}
      <button
        className="add-login"
        onClick={() =>
          setDraft({
            ...draft,
            credentials: [
              ...draft.credentials,
              newCredential({ label: draft.company || [draft.first_name, draft.last_name].filter(Boolean).join(" ") }),
            ],
          })
        }
      >
        + Add Login
      </button>
      {removeIndex !== null && draft.credentials[removeIndex] && (
        <ConfirmDialog
          title="Remove login?"
          message={
            <>
              Remove the login <strong>"{draft.credentials[removeIndex].label || "untitled"}"</strong> from this contact?
              It is removed for good when you Save.
            </>
          }
          confirmLabel="Remove Login"
          danger
          onCancel={() => setRemoveIndex(null)}
          onConfirm={() => {
            const i = removeIndex;
            setRemoveIndex(null);
            setDraft({ ...draft, credentials: draft.credentials.filter((_, j) => j !== i) });
          }}
        />
      )}
    </div>
  );
}
