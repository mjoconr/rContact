import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useIsMobile } from "../hooks";
import { fieldSpelling, NO_SPELLING, PROSE } from "../spelling";
import { AddressLookup } from "./AddressLookup";
import type { Address, LabeledValue } from "../types";
import { emptyAddress } from "../types";

export function Field(props: {
  label: string;
  value: string;
  onChange?: (v: string) => void;
  multiline?: boolean;
  placeholder?: string;
  type?: string;
  wide?: boolean;
  autoComplete?: string;
  className?: string;
  onFocus?: () => void;
  onBlur?: () => void;
  autoFocus?: boolean;
  autoCorrect?: string;
  spellCheck?: boolean;
  /** Password fields only: hide the Show / Hide button (e.g. TokenField, which has its own Paste button). */
  noReveal?: boolean;
  /** Optional DOM id for the input (lets callers focus it, e.g. to point at a missing value). */
  id?: string;
}) {
  const ro = !props.onChange;
  const autoId = useId();
  const id = props.id ?? autoId;
  if (props.type === "password" && !props.multiline && !props.noReveal) {
    return (
      <div className={`field ${props.wide ? "wide" : ""}${props.className ? ` ${props.className}` : ""}`}>
        <label className="field-label" htmlFor={id}>
          {props.label}
        </label>
        <PasswordInput
          id={id}
          value={props.value}
          readOnly={ro}
          placeholder={props.placeholder}
          autoComplete={props.autoComplete ?? "off"}
          spellCheck={false}
          autoCorrect="off"
          autoFocus={props.autoFocus}
          onFocus={props.onFocus}
          onBlur={props.onBlur}
          onChange={props.onChange}
        />
      </div>
    );
  }
  return (
    <label className={`field ${props.wide ? "wide" : ""}${props.className ? ` ${props.className}` : ""}`}>
      <span className="field-label">{props.label}</span>
      {props.multiline ? (
        <textarea
          value={props.value}
          readOnly={ro}
          placeholder={props.placeholder}
          rows={6}
          onFocus={props.onFocus}
          onBlur={props.onBlur}
          onChange={(e) => props.onChange?.(e.target.value)}
          spellCheck={fieldSpelling(props).spellCheck}
          autoCorrect={fieldSpelling(props).autoCorrect}
        />
      ) : (
        <input
          value={props.value}
          readOnly={ro}
          type={props.type ?? "text"}
          placeholder={props.placeholder}
          autoComplete={props.autoComplete ?? "off"}
          spellCheck={fieldSpelling(props).spellCheck}
          autoCorrect={fieldSpelling(props).autoCorrect}
          autoFocus={props.autoFocus}
          onChange={(e) => props.onChange?.(e.target.value)}
        />
      )}
    </label>
  );
}

/**
 * Password input with a dedicated Show / Hide button beside it (outside the input, so a long
 * password never runs under the button and tapping it never selects the text).
 */
export function PasswordInput(props: {
  id?: string;
  value: string;
  onChange?: (v: string) => void;
  readOnly?: boolean;
  placeholder?: string;
  autoComplete?: string;
  spellCheck?: boolean;
  autoCorrect?: string;
  autoFocus?: boolean;
  onFocus?: () => void;
  onBlur?: () => void;
  /** Changing this hides the password again (e.g. when switching vaults). */
  resetKey?: unknown;
}) {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    setShown(false);
  }, [props.resetKey]);
  return (
    <div className="pw-toggle-row">
      <input
        id={props.id}
        value={props.value}
        readOnly={props.readOnly}
        type={shown ? "text" : "password"}
        placeholder={props.placeholder}
        autoComplete={props.autoComplete ?? "off"}
        spellCheck={props.spellCheck ?? false}
        autoCorrect={props.autoCorrect ?? "off"}
        autoCapitalize="off"
        autoFocus={props.autoFocus}
        onFocus={props.onFocus}
        onBlur={props.onBlur}
        onChange={(e) => props.onChange?.(e.target.value)}
      />
      <button
        type="button"
        className="pw-toggle"
        // Keep focus (and the caret / selection) in the input when the button is tapped.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => setShown((s) => !s)}
        aria-pressed={shown}
        aria-label={shown ? "Hide password" : "Show password"}
        aria-controls={props.id}
      >
        {shown ? "Hide" : "Show"}
      </button>
    </div>
  );
}

/** Sync token input with a compact "Paste" button (clipboard text, whitespace stripped). */
export function TokenField(props: { label: string; value: string; onChange: (v: string) => void }) {
  const [note, setNote] = useState<{ text: string; bad: boolean } | null>(null);
  const paste = async () => {
    try {
      const text = (await navigator.clipboard.readText()).replace(/\s+/g, "");
      if (!text) {
        setNote({ text: "The clipboard is empty.", bad: true });
        return;
      }
      props.onChange(text);
      setNote({ text: "Pasted from clipboard.", bad: false });
    } catch {
      setNote({ text: "Couldn't read the clipboard — allow paste access, or paste into the field with Ctrl/⌘+V.", bad: true });
    }
  };
  return (
    <div className="token-field">
      <div className="token-field-row">
        <Field label={props.label} type="password" noReveal value={props.value} onChange={(v) => { props.onChange(v); setNote(null); }} />
        <button type="button" className="token-paste" onClick={paste} title="Paste the token from the clipboard">
          Paste
        </button>
      </div>
      {note && <p className={note.bad ? "error" : "ok"} style={{ margin: "0 0 8px", fontSize: "0.85em" }}>{note.text}</p>}
    </div>
  );
}

/**
 * Single-line value that wraps instead of truncating (phones only): a long email address or URL
 * grows the box to as many lines as it needs. Newlines are never stored.
 */
function WrappingValue(props: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  inputMode?: "email" | "url" | "tel" | "text";
}) {
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [props.value]);
  return (
    <textarea
      ref={ref}
      className="list-value list-value-wrap"
      rows={1}
      value={props.value}
      placeholder={props.placeholder}
      inputMode={props.inputMode}
      autoCapitalize="off"
      autoCorrect="off"
      spellCheck={false}
      onChange={(e) => props.onChange(e.target.value.replace(/[\r\n]+/g, " "))}
      onKeyDown={(e) => e.key === "Enter" && e.preventDefault()}
    />
  );
}

export function LabeledList(props: {
  title: string;
  items: LabeledValue[];
  labels: string[];
  onChange: (items: LabeledValue[]) => void;
  placeholder?: string;
  /** Show an "ext" column (phone numbers). */
  showExt?: boolean;
  /** Keyboard hint for the value on phones. */
  inputMode?: "email" | "url" | "tel" | "text";
}) {
  const mobile = useIsMobile();
  const set = (i: number, patch: Partial<LabeledValue>) =>
    props.onChange(props.items.map((it, j) => (j === i ? { ...it, ...patch } : it)));
  return (
    <div className="list-editor">
      <div className="list-editor-head">
        <h3>{props.title}</h3>
        <button onClick={() => props.onChange([...props.items, { label: props.labels[0] ?? "", value: "" }])}>+ Add</button>
      </div>
      {props.items.length === 0 && <p className="muted">None yet.</p>}
      {props.items.map((it, i) => (
        <div className={`list-row${props.showExt ? " has-ext" : ""}`} key={i}>
          <input
            className="list-label"
            list={`labels-${props.title}`}
            value={it.label}
            onChange={(e) => set(i, { label: e.target.value })}
            spellCheck={false}
            autoCorrect="off"
          />
          {mobile ? (
            <WrappingValue
              value={it.value}
              placeholder={props.placeholder}
              inputMode={props.inputMode}
              onChange={(v) => set(i, { value: v })}
            />
          ) : (
            <input
              className="list-value"
              value={it.value}
              placeholder={props.placeholder}
              onChange={(e) => set(i, { value: e.target.value })}
              {...NO_SPELLING}
            />
          )}
          {props.showExt && (
            <input
              className="list-ext"
              value={it.ext ?? ""}
              placeholder="ext"
              aria-label="Extension"
              onChange={(e) => set(i, { ext: e.target.value })}
              {...NO_SPELLING}
            />
          )}
          <button className="icon-btn danger" aria-label="Remove" onClick={() => props.onChange(props.items.filter((_, j) => j !== i))}>
            ✕
          </button>
        </div>
      ))}
      <datalist id={`labels-${props.title}`}>
        {props.labels.map((l) => (
          <option key={l} value={l} />
        ))}
      </datalist>
    </div>
  );
}

export function AddressEditor(props: { address: Address; onChange: (a: Address) => void; onRemove?: () => void }) {
  const a = props.address;
  const set = (patch: Partial<Address>) => props.onChange({ ...a, ...patch });
  return (
    <div className="address-editor">
      <AddressLookup
        address={a}
        onApply={props.onChange}
        heading={
          <div className="list-editor-head">
            <input className="list-label strong" value={a.label} onChange={(e) => set({ label: e.target.value })} {...PROSE} />
            {props.onRemove && (
              <button className="icon-btn danger" aria-label="Remove address" onClick={props.onRemove}>
                ✕
              </button>
            )}
          </div>
        }
      />
      <div className="grid2">
        <Field spellCheck autoCorrect="on" label="Street" value={a.street} onChange={(v) => set({ street: v })} multiline={false} wide />
        <Field spellCheck autoCorrect="on" label="City / Suburb" value={a.city} onChange={(v) => set({ city: v })} />
        <Field label="State" value={a.state} onChange={(v) => set({ state: v })} />
        <Field label="Postcode" value={a.zip} onChange={(v) => set({ zip: v })} />
        <Field spellCheck autoCorrect="on" label="Country" value={a.country} onChange={(v) => set({ country: v })} />
      </div>
    </div>
  );
}

export { emptyAddress };
