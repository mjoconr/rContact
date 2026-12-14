import type { ContactSummary } from "./types";

/** Which field the type-to-jump buffer is matched against. */
export type JumpField = "company" | "name";

/** The column a click landed in (decides the field and where the search pill is drawn). */
export type JumpColumn = "company" | "last" | "first";

/**
 * Quick search waits for Enter. After this long without a key press the typed text is
 * forgotten, so a half-typed search does not sit in the header forever.
 */
export const JUMP_IDLE_MS = 10000;

export function fieldForColumn(col: JumpColumn): JumpField {
  return col === "company" ? "company" : "name";
}

const norm = (s: string | null | undefined) => (s ?? "").replace(/\s+/g, " ").trim().toLowerCase();

/** Does this contact match the typed text? Case-insensitive prefix match, never a substring match. */
export function contactMatches(c: ContactSummary, field: JumpField, typed: string): boolean {
  // Keep inner spaces ("john sm"), drop only leading ones.
  const q = typed.replace(/\s+/g, " ").replace(/^ /, "").toLowerCase();
  if (!q) return false;
  if (field === "company") return norm(c.company).startsWith(q);
  const first = norm(c.first_name);
  const last = norm(c.last_name);
  return (
    first.startsWith(q) ||
    last.startsWith(q) ||
    `${first} ${last}`.trim().startsWith(q) ||
    `${last} ${first}`.trim().startsWith(q)
  );
}

/** Index of the first contact (in the list's current order) matching the typed text, or -1. */
export function findJumpMatch(contacts: readonly ContactSummary[], field: JumpField, typed: string): number {
  return contacts.findIndex((c) => contactMatches(c, field, typed));
}

/** The next typed buffer after a key press, or null when the key is not part of type-to-jump. */
export function nextJumpBuffer(buffer: string, key: string): string | null {
  if (key === "Backspace") return buffer ? buffer.slice(0, -1) : null;
  if (key === "Escape") return buffer ? "" : null;
  if (key.length !== 1) return null; // arrows, Enter, Tab, F-keys, dead keys…
  if (key === " " && !buffer) return null; // a leading space is not a search
  if (key < " " || key === "\x7f") return null;
  return buffer + key;
}

/** What a key press does to the quick search. Typing only edits the buffer; Enter commits it. */
export type JumpKeyAction =
  | { kind: "buffer"; buffer: string }
  | { kind: "commit" }
  | { kind: "cancel" }
  | { kind: "none" };

export function jumpKeyAction(buffer: string, key: string): JumpKeyAction {
  if (key === "Enter") return buffer ? { kind: "commit" } : { kind: "none" };
  if (key === "Escape") return buffer ? { kind: "cancel" } : { kind: "none" };
  const next = nextJumpBuffer(buffer, key);
  return next === null ? { kind: "none" } : { kind: "buffer", buffer: next };
}
