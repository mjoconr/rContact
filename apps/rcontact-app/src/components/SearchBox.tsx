import { useEffect, useRef, useState } from "react";

// The Web Speech API is not part of TypeScript's DOM typings; describe only what is used.
type SpeechResultLike = { 0: { transcript: string }; isFinal: boolean; length: number };
type SpeechEventLike = { results: ArrayLike<SpeechResultLike> };
type RecognitionLike = {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((e: SpeechEventLike) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
};
type RecognitionCtor = new () => RecognitionLike;

function speechCtor(): RecognitionCtor | null {
  const w = window as unknown as { SpeechRecognition?: RecognitionCtor; webkitSpeechRecognition?: RecognitionCtor };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null;
}

/**
 * Search field with a one-tap "×" clear button and, when the web view exposes the Web Speech API,
 * a mic button that dictates into the box. (The iOS keyboard's own dictation key also works with
 * this field: it is type="search" with inputMode/enterKeyHint set.)
 */
export function SearchBox(props: { value: string; onChange: (v: string) => void }) {
  const inputRef = useRef<HTMLInputElement>(null);
  const recRef = useRef<RecognitionLike | null>(null);
  const [listening, setListening] = useState(false);
  const [canSpeak] = useState(() => speechCtor() !== null);

  useEffect(() => () => recRef.current?.stop(), []);

  const toggleMic = () => {
    if (listening) {
      recRef.current?.stop();
      return;
    }
    const Ctor = speechCtor();
    if (!Ctor) return;
    const rec = new Ctor();
    rec.lang = navigator.language || "en-AU";
    rec.interimResults = true;
    rec.continuous = false;
    rec.onresult = (e) => {
      let text = "";
      for (let i = 0; i < e.results.length; i++) text += e.results[i][0].transcript;
      props.onChange(text.trim());
    };
    rec.onerror = () => setListening(false);
    rec.onend = () => {
      setListening(false);
      recRef.current = null;
    };
    recRef.current = rec;
    try {
      rec.start();
      setListening(true);
    } catch {
      setListening(false);
    }
  };

  const hasText = props.value.length > 0;
  // Keep the keyboard up (and the caret in the box) when tapping the buttons.
  const keepFocus = (e: React.PointerEvent) => e.preventDefault();
  return (
    <div className={`search-box${canSpeak ? " has-mic" : ""}${hasText ? " has-text" : ""}`}>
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
        placeholder="🔍 Search names, phones, notes…"
        value={props.value}
        onChange={(e) => props.onChange(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && inputRef.current?.blur()}
        aria-label="Search"
      />
      <div className="search-actions">
        {hasText && (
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
            aria-label={listening ? "Stop dictation" : "Search by voice"}
            aria-pressed={listening}
            onPointerDown={keepFocus}
            onClick={toggleMic}
          >
            🎤
          </button>
        )}
      </div>
    </div>
  );
}
