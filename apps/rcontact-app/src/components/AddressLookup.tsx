import { useEffect, useRef, useState, type ReactNode } from "react";
import { backend, errorText } from "../api";
import {
  ADDRESS_LOOKUP_EVENT,
  applySuggestion,
  buildLookupQuery,
  loadAddressLookupEnabled,
  suggestionPreview,
} from "../addressLookup";
import type { Address, AddressSuggestion } from "../types";

type AddressParts = Pick<Address, "street" | "city" | "state" | "zip" | "country">;

/** Follows the Settings → General "Address lookup" toggle. */
export function useAddressLookupEnabled(): boolean {
  const [enabled, setEnabled] = useState(loadAddressLookupEnabled);
  useEffect(() => {
    const update = () => setEnabled(loadAddressLookupEnabled());
    window.addEventListener(ADDRESS_LOOKUP_EVENT, update);
    window.addEventListener("storage", update);
    return () => {
      window.removeEventListener(ADDRESS_LOOKUP_EVENT, update);
      window.removeEventListener("storage", update);
    };
  }, []);
  return enabled;
}

/**
 * An address card header with a Look up button, and the inline lookup bar under it.
 * Only the text in the bar is sent, and only when the user presses Search (or Enter).
 */
export function AddressLookup<T extends AddressParts>(props: { heading: ReactNode; address: T; onApply: (a: T) => void }) {
  const enabled = useAddressLookupEnabled();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [results, setResults] = useState<AddressSuggestion[] | null>(null);
  const [err, setErr] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const seq = useRef(0);

  useEffect(() => {
    if (open) inputRef.current?.focus();
  }, [open]);
  useEffect(() => {
    if (!enabled) setOpen(false);
  }, [enabled]);

  const start = () => {
    setQuery(buildLookupQuery(props.address));
    setResults(null);
    setErr("");
    setOpen(true);
  };
  const close = () => {
    seq.current++;
    setOpen(false);
    setBusy(false);
    setResults(null);
    setErr("");
  };
  const search = async () => {
    const q = query.trim();
    if (!q || busy) return;
    const mine = ++seq.current;
    setBusy(true);
    setErr("");
    setResults(null);
    try {
      const lang = typeof navigator !== "undefined" ? navigator.language : undefined;
      const found = await backend.lookupAddress(q, lang);
      if (mine === seq.current) setResults(found);
    } catch (e) {
      if (mine === seq.current) setErr(errorText(e));
    } finally {
      if (mine === seq.current) setBusy(false);
    }
  };
  const choose = (s: AddressSuggestion) => {
    props.onApply(applySuggestion(props.address, s));
    close();
  };

  return (
    <>
      <div className="address-lookup-head">
        {props.heading}
        {enabled && !open && (
          <button type="button" className="address-lookup-btn" onClick={start} title="Find this address and fill in the fields">
            Look up
          </button>
        )}
      </div>
      {enabled && open && (
        <div className="address-lookup" role="search">
          <form
            className="address-lookup-bar"
            onSubmit={(e) => {
              e.preventDefault();
              void search();
            }}
          >
            <input
              ref={inputRef}
              type="text"
              value={query}
              placeholder="Type part of an address, e.g. 1 King William St Adelaide"
              aria-label="Address to look up"
              autoComplete="off"
              spellCheck
              autoCorrect="on"
              enterKeyHint="search"
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  close();
                }
              }}
            />
            <button type="submit" className="primary" disabled={busy || !query.trim()}>
              {busy ? "Searching…" : "Search"}
            </button>
            <button type="button" onClick={close}>
              Close
            </button>
          </form>
          {err && <p className="error address-lookup-msg">{err}</p>}
          {results && results.length === 0 && (
            <p className="hint address-lookup-msg">No matches. Try fewer words, or add the suburb or country.</p>
          )}
          {results && results.length > 0 && (
            <ul className="address-lookup-results">
              {results.map((s, i) => (
                <li key={i}>
                  <button type="button" onClick={() => choose(s)}>
                    <span className="address-lookup-line">{suggestionPreview(s) || s.display_name}</span>
                    {s.display_name && <span className="address-lookup-full">{s.display_name}</span>}
                  </button>
                </li>
              ))}
            </ul>
          )}
          <p className="hint address-lookup-msg address-lookup-credit">Results from OpenStreetMap. Pick one to fill in the address.</p>
        </div>
      )}
    </>
  );
}
