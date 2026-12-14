import { useEffect, useRef, useState } from "react";
import { backend, errorText } from "../api";
import type { VoiceEvent } from "../types";

/** Anything that means a dialog / popup owns the keyboard (Modal, confirm + update dialogs, QR scanner, menus). */
export const MODAL_SELECTOR = ".modal-backdrop, .sheet-overlay, .scan-overlay, .more-popover, [role=dialog], [role=alertdialog], [aria-modal=true]";

const PERMISSION_HINT = "Enable Microphone & Speech Recognition for rContact in iOS Settings.";

/** Crisp microphone glyph (inherits the button colour). */
function MicIcon() {
  return (
    <svg
      className="mic-icon"
      width="18"
      height="18"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      <rect x="9" y="2.5" width="6" height="12" rx="3" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0" />
      <path d="M12 17.5V21" />
      <path d="M8.5 21h7" />
    </svg>
  );
}

/**
 * Search field with a one-tap "×" clear button and, on iPhone, a native voice-search mic
 * (Apple Speech via the `voice-search` plugin). The list filters live as words arrive;
 * listening stops on a second tap or by itself after a short pause, leaving the text in
 * the box. On desktop / browser the mic is hidden (the backend reports it unavailable).
 */
export function SearchBox(props: {
  value: string;
  onChange: (v: string) => void;
  /** Desktop: Enter jumps to the first match (the caller selects it). Without it, Enter just closes the keyboard. */
  onEnter?: () => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  const onChangeRef = useRef(props.onChange);
  onChangeRef.current = props.onChange;
  const valueRef = useRef(props.value);
  valueRef.current = props.value;
  const sessionRef = useRef(0);
  const listeningRef = useRef(false);
  const hintTimer = useRef<number | undefined>(undefined);
  const [canSpeak, setCanSpeak] = useState(false);
  const [listening, setListeningState] = useState(false);
  const [hint, setHint] = useState<string | null>(null);

  const setListening = (v: boolean) => {
    listeningRef.current = v;
    setListeningState(v);
  };

  const showHint = (text: string) => {
    setHint(text);
    window.clearTimeout(hintTimer.current);
    hintTimer.current = window.setTimeout(() => setHint(null), 7000);
  };

  useEffect(() => {
    let alive = true;
    backend
      .voiceSearchAvailable()
      .then((a) => alive && setCanSpeak(a.available))
      .catch(() => alive && setCanSpeak(false));
    return () => {
      alive = false;
      window.clearTimeout(hintTimer.current);
      // Leaving the screen releases the microphone.
      if (listeningRef.current) {
        sessionRef.current++;
        void backend.voiceSearchStop().catch(() => {});
      }
    };
  }, []);

  // Type-to-search: with a contact row selected (focus on the list or nowhere in particular) just start
  // typing and the text goes into this box; Esc clears it. Never fires while a text field, a dialog or an
  // open menu has the keyboard, or for Ctrl / Cmd / Alt shortcuts.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const input = inputRef.current;
      if (!input || e.defaultPrevented || e.isComposing) return;
      const t = e.target instanceof HTMLElement ? e.target : null;
      if (t === input) return; // the box's own handler deals with Enter / Esc
      if (t && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable)) return;
      if (document.querySelector(MODAL_SELECTOR)) return;
      if (e.key === "Escape") {
        if (valueRef.current) {
          e.preventDefault();
          onChangeRef.current("");
        }
        return;
      }
      const altGr = typeof e.getModifierState === "function" && e.getModifierState("AltGraph");
      if (!altGr && (e.ctrlKey || e.metaKey || e.altKey)) return;
      if (e.key.length !== 1) return; // arrows, F-keys, Tab, dead keys…
      // Space still presses a focused button, and never starts a search.
      if (e.key === " " && (!valueRef.current || (t && /^(BUTTON|A|SUMMARY)$/.test(t.tagName)))) return;
      e.preventDefault();
      const next = valueRef.current + e.key;
      valueRef.current = next;
      onChangeRef.current(next);
      input.focus();
      window.requestAnimationFrame(() => input.setSelectionRange(next.length, next.length));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const onInputKey = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      if (props.onEnter) {
        e.preventDefault();
        props.onEnter();
      } else {
        inputRef.current?.blur();
      }
    } else if (e.key === "Escape" && props.value) {
      e.preventDefault();
      e.stopPropagation();
      props.onChange("");
    }
  };

  const startVoice = async () => {
    const session = ++sessionRef.current;
    setHint(null);
    onChangeRef.current(""); // a fresh spoken search
    inputRef.current?.blur(); // keyboard down so the filtered list is visible
    setListening(true);
    const onEvent = (e: VoiceEvent) => {
      if (session !== sessionRef.current) return;
      if (e.type === "result") {
        onChangeRef.current(e.text.trim());
      } else {
        setListening(e.listening);
        if (!e.listening && e.error) {
          showHint(e.errorCode === "permissionDenied" ? PERMISSION_HINT : e.error);
        }
      }
    };
    try {
      await backend.voiceSearchStart(onEvent);
    } catch (err) {
      if (session !== sessionRef.current) return;
      setListening(false);
      const msg = errorText(err);
      showHint(/permission|settings|denied/i.test(msg) ? PERMISSION_HINT : msg);
    }
  };

  const toggleMic = () => {
    if (listeningRef.current) {
      setListening(false);
      void backend.voiceSearchStop().catch(() => {});
      return;
    }
    void startVoice();
  };

  const hasText = props.value.length > 0;
  // Keep the keyboard up (and the caret in the box) when tapping the clear button.
  const keepFocus = (e: React.PointerEvent) => e.preventDefault();
  return (
    <div
      className={`search-box${canSpeak ? " has-mic" : ""}${hasText ? " has-text" : ""}${listening ? " is-listening" : ""}`}
    >
      <input
        ref={inputRef}
        className="search"
        type="search"
        inputMode="search"
        enterKeyHint="search"
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        placeholder={listening ? "Listening…" : "🔍 Search names, phones, notes…"}
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
        onKeyDown={onInputKey}
        aria-label="Search"
      />
      <div className="search-actions">
        {hasText && !listening && (
          <button
            type="button"
            className="search-clear"
            aria-label="Clear search"
            onPointerDown={keepFocus}
            onClick={() => {
              props.onChange("");
              inputRef.current?.focus();
            }}
          >
            ✕
          </button>
        )}
        {canSpeak && (
          <button
            type="button"
            className={`search-mic${listening ? " listening" : ""}`}
            aria-label={listening ? "Stop voice search" : "Search by voice"}
            aria-pressed={listening}
            onClick={toggleMic}
          >
            <MicIcon />
          </button>
        )}
      </div>
      {hint && (
        <div className="search-hint" role="status" onClick={() => setHint(null)}>
          {hint}
        </div>
      )}
    </div>
  );
}
