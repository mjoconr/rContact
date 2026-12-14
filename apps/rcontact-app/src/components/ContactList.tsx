import { useEffect, useRef, useState, type ReactNode } from "react";
import { JUMP_RESET_MS, fieldForColumn, findJumpMatch, nextJumpBuffer, type JumpColumn } from "../listJump";
import type { ContactSummary } from "../types";
import { MODAL_SELECTOR } from "./SearchBox";

export const LETTERS = ["All", ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""), "#"];

export function AlphabetBar(props: { letter: string; onLetter: (l: string) => void; vertical?: boolean }) {
  return (
    <nav className={`alpha ${props.vertical ? "vertical" : ""}`} aria-label="Filter by letter">
      {LETTERS.map((l) => (
        <button
          key={l}
          className={props.letter === l ? "active" : ""}
          onClick={() => props.onLetter(l)}
          aria-pressed={props.letter === l}
        >
          {l}
        </button>
      ))}
    </nav>
  );
}

function KeyBadge({ c }: { c: ContactSummary }) {
  if (c.flagged_notes) return <span className="key-badge warn" title="Notes look like they contain a password">🔑</span>;
  if (c.has_logins) return <span className="key-badge" title={`${c.login_count} saved login(s)`}>🔑</span>;
  return null;
}

function SharedBadge({ c }: { c: ContactSummary }) {
  if (!c.shared_count) return null;
  return (
    <span className="shared-badge" title={`Shared into ${c.shared_count} other vault${c.shared_count > 1 ? "s" : ""}`}>
      Shared
    </span>
  );
}

/** Small magnifier for the type-to-jump pill. */
function MagnifierIcon() {
  return (
    <svg className="jump-icon" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" aria-hidden="true" focusable="false">
      <circle cx="10.5" cy="10.5" r="6.5" />
      <path d="M15.5 15.5 21 21" />
    </svg>
  );
}

interface JumpState {
  text: string;
  miss: boolean;
  /** The column that was clicked: it decides the matched field and carries the pill. */
  col: JumpColumn;
  show: boolean;
}

export function ContactTable(props: {
  contacts: ContactSummary[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  // Keep the selected row visible (after Enter in the search box, or arrow-key moves).
  const firstId = props.contacts[0]?.id ?? "";
  useEffect(() => {
    document.querySelector("table.contacts tr.selected")?.scrollIntoView({ block: "nearest" });
  }, [props.selectedId, firstId]);

  // Type-to-jump: click a row, then type, and the selection jumps to the first row whose company (or first /
  // last name) starts with the typed text. It never filters the list; the box at the top does that.
  const colRef = useRef<JumpColumn>("company");
  const bufRef = useRef("");
  const timerRef = useRef<number | undefined>(undefined);
  const [jump, setJump] = useState<JumpState>({ text: "", miss: false, col: "company", show: false });
  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  const endJump = () => {
    window.clearTimeout(timerRef.current);
    bufRef.current = "";
    setJump((j) => (j.show ? { ...j, show: false } : j));
  };

  const typeJump = (next: string) => {
    window.clearTimeout(timerRef.current);
    bufRef.current = next;
    if (!next) {
      setJump((j) => ({ ...j, show: false }));
      return;
    }
    const col = colRef.current;
    const i = findJumpMatch(props.contacts, fieldForColumn(col), next);
    if (i >= 0 && props.contacts[i].id !== props.selectedId) props.onSelect(props.contacts[i].id);
    setJump({ text: next, miss: i < 0, col, show: true });
    // A pause starts a fresh search.
    timerRef.current = window.setTimeout(endJump, JUMP_RESET_MS);
  };

  // Which column was clicked decides what typing matches (the number and key columns keep the last choice).
  const onRowClick = (e: React.MouseEvent, id: string) => {
    const col = (e.target as HTMLElement).closest("td")?.dataset.col;
    if (col === "company" || col === "last" || col === "first") colRef.current = col;
    endJump();
    props.onSelect(id);
  };

  // The list is focusable, so clicking a row puts the keyboard on it: ↑ / ↓ / Home / End move the
  // selection, and typing jumps to the first match. (Typing with focus anywhere else still starts the
  // full search in the box at the top, see SearchBox.)
  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget || e.nativeEvent.isComposing || props.contacts.length === 0) return;
    const altGr = typeof e.getModifierState === "function" && e.getModifierState("AltGraph");
    if (!altGr && (e.ctrlKey || e.metaKey || e.altKey)) return;
    if (document.querySelector(MODAL_SELECTOR)) return;
    const typed = nextJumpBuffer(bufRef.current, e.key);
    if (typed !== null) {
      e.preventDefault(); // also keeps the window-level type-to-search in SearchBox out of it
      typeJump(typed);
      return;
    }
    const i = props.contacts.findIndex((c) => c.id === props.selectedId);
    let j: number;
    if (e.key === "ArrowDown") j = Math.min(props.contacts.length - 1, i + 1);
    else if (e.key === "ArrowUp") j = Math.max(0, i < 0 ? 0 : i - 1);
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = props.contacts.length - 1;
    else return;
    e.preventDefault();
    endJump();
    if (j !== i) props.onSelect(props.contacts[j].id);
  };

  const field = fieldForColumn(jump.col);
  const th = (col: JumpColumn, label: string) => {
    const target = jump.show && fieldForColumn(col) === field;
    const hasPill = jump.col === col && jump.text !== "";
    return (
      <th className={`${target ? "jump-target" : ""}${hasPill ? " jump-anchor" : ""}`}>
        {label}
        {hasPill && (
          <span className={`jump-pill${jump.show ? " show" : ""}${jump.miss ? " miss" : ""}`} aria-hidden={!jump.show} role="status">
            <MagnifierIcon />
            <span className="jump-text">{jump.text}</span>
          </span>
        )}
      </th>
    );
  };

  return (
    <div className="table-wrap" id="contact-table" tabIndex={0} onKeyDown={onKeyDown}>
      <table className="contacts">
        <thead>
          <tr>
            <th className="num">#</th>
            {th("company", "Company")}
            {th("last", "Last")}
            {th("first", "First")}
            <th className="badge-col" aria-label="Logins" />
          </tr>
        </thead>
        <tbody>
          {props.contacts.map((c, i) => (
            <tr
              key={c.id}
              className={`${i % 2 ? "odd" : "even"} ${props.selectedId === c.id ? "selected" : ""}`}
              onClick={(e) => onRowClick(e, c.id)}
              title={c.snippet ?? undefined}
            >
              <td className="num">{c.row_num ?? i + 1}</td>
              <td data-col="company">
                {c.company}
                {c.is_conflict_copy && <span className="tag">conflict copy</span>}
              </td>
              <td data-col="last">{c.last_name}</td>
              <td data-col="first">
                {c.first_name}
                <SharedBadge c={c} />
              </td>
              <td className="badge-col">
                <KeyBadge c={c} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {props.contacts.length === 0 && <p className="muted center">No matching contacts.</p>}
    </div>
  );
}

/** Phone layout: big tappable rows. */
export function MobileList(props: { contacts: ContactSummary[]; onSelect: (id: string) => void; footer?: ReactNode }) {
  return (
    <ul className="mobile-list">
      {props.contacts.map((c) => (
        <li key={c.id}>
          <button onClick={() => props.onSelect(c.id)}>
            <span className="ml-main">
              <span className="ml-name">{c.display_name || "(no name)"}</span>
              {c.company && c.display_name !== c.company && <span className="ml-sub">{c.company}</span>}
              {c.snippet && <span className="ml-snippet">{c.snippet}</span>}
            </span>
            <SharedBadge c={c} />
            <KeyBadge c={c} />
            <span className="chev">›</span>
          </button>
        </li>
      ))}
      {props.contacts.length === 0 && <li className="muted center">No matching contacts.</li>}
      {props.footer && <li className="mobile-list-footer">{props.footer}</li>}
    </ul>
  );
}
