/**
 * On-demand address lookup (OpenStreetMap Nominatim, through the Rust side). Nothing is sent
 * while typing: only the text in the lookup bar, and only when the user presses Search.
 */
import type { Address, AddressSuggestion } from "./types";

export const ADDRESS_LOOKUP_KEY = "rcontact.addressLookup";
/** Fired on window when the Settings toggle changes, so open address cards update at once. */
export const ADDRESS_LOOKUP_EVENT = "rcontact-address-lookup-changed";

type Store = Pick<Storage, "getItem" | "setItem">;

function store(): Store | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** Address lookup is on unless the user turned it off in Settings → General. */
export function loadAddressLookupEnabled(s: Store | null = store()): boolean {
  try {
    return s?.getItem(ADDRESS_LOOKUP_KEY) !== "off";
  } catch {
    return true;
  }
}

export function saveAddressLookupEnabled(enabled: boolean, s: Store | null = store()): void {
  try {
    s?.setItem(ADDRESS_LOOKUP_KEY, enabled ? "on" : "off");
  } catch {
    // Storage unavailable: the setting just isn't remembered.
  }
  if (typeof window !== "undefined" && typeof window.dispatchEvent === "function") {
    window.dispatchEvent(new Event(ADDRESS_LOOKUP_EVENT));
  }
}

type AddressParts = Pick<Address, "street" | "city" | "state" | "zip" | "country">;

/** The lookup bar's starting text: what the address card already holds ("1 Main St, Adelaide, SA 5000, Australia"). */
export function buildLookupQuery(a: AddressParts): string {
  const clean = (v: string | undefined) => (v ?? "").replace(/\s+/g, " ").trim();
  const stateZip = [clean(a.state), clean(a.zip)].filter(Boolean).join(" ");
  return [clean(a.street), clean(a.city), stateZip, clean(a.country)].filter(Boolean).join(", ");
}

/**
 * Fill the address from a chosen suggestion. Fields the suggestion has replace what was there;
 * fields it doesn't have (e.g. no street for a town-only match) are left as they were.
 */
export function applySuggestion<T extends AddressParts>(a: T, s: AddressSuggestion): T {
  const pick = (next: string, prev: string) => (next.trim() ? next.trim() : prev);
  return {
    ...a,
    street: pick(s.street, a.street),
    city: pick(s.city, a.city),
    state: pick(s.state, a.state),
    zip: pick(s.zip, a.zip),
    country: pick(s.country, a.country),
  };
}

/** A short structured preview of what a suggestion will fill in. */
export function suggestionPreview(s: AddressSuggestion): string {
  return buildLookupQuery(s);
}
