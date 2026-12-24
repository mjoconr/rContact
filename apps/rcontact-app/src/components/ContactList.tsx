import { useEffect, useRef, useState, type ReactNode } from "react";
import { JUMP_IDLE_MS, fieldForColumn, jumpKeyAction, findJumpMatch, type JumpColumn } from "../listJump";
import { contactKey, type ContactSummary } from "../types";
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

function VaultBadge({ c }: { c: ContactSummary }) {
  if (!c.linked || !c.vault_name) return null;
  return (
    <span className="vault-badge" title={`This contact lives in ${c.vault_name}`}>
      {c.vault_name}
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
  const firstId = props.contacts[0] ? contactKey(props.contacts[0]) : "";
  useEffect(() => {
    document.querySelector("table.contacts tr.selected")?.scrollIntoView({ block: "nearest" });
  }, [props.selectedId, firstId]);

  // Quick search: click a row, type a few letters (shown in the column header pill), then press Enter to
  // jump to the first row whose company (or first / last name) starts with the typed text. Typing alone
  // never moves the selection. It never filters the list; the box at the top does that.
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

  // Show the typed text and whether anything would match, without moving the selection.
  const editJump = (next: string) => {
    window.clearTimeout(timerRef.current);
    bufRef.current = next;
    if (!next) {
      setJump((j) => ({ ...j, show: false }));
      return;
    }
    const col = colRef.current;
    const miss = findJumpMatch(props.contacts, fieldForColumn(col), next) < 0;
    setJump({ text: next, miss, col, show: true });
    timerRef.current = window.setTimeout(endJump, JUMP_IDLE_MS);
  };

  // Enter: jump to the first match (if there is one), then clear.
  const commitJump = () => {
    const typed = bufRef.current;
    const i = findJumpMatch(props.contacts, fieldForColumn(colRef.current), typed);
    endJump();
    if (i >= 0 && contactKey(props.contacts[i]) !== props.selectedId) props.onSelect(contactKey(props.contacts[i]));
  };

  // Which column was clicked decides what typing matches (the number and key columns keep the last choice).
  const onRowClick = (e: React.MouseEvent, id: string) => {
    const col = (e.target as HTMLElement).closest("td")?.dataset.col;
    if (col === "company" || col === "last" || col === "first") colRef.current = col;
    endJump();
    props.onSelect(id);
  };

  // The list is focusable, so clicking a row puts the keyboard on it: ↑ / ↓ / Home / End move the
  // selection, and typing builds the quick search. (Typing with focus anywhere else still starts the
  // full search in the box at the top, see SearchBox.)
  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget || e.nativeEvent.isComposing || props.contacts.length === 0) return;
    const altGr = typeof e.getModifierState === "function" && e.getModifierState("AltGraph");
    if (!altGr && (e.ctrlKey || e.metaKey || e.altKey)) return;
    if (document.querySelector(MODAL_SELECTOR)) return;
    const action = jumpKeyAction(bufRef.current, e.key);
    if (action.kind === "buffer") {
      e.preventDefault(); // also keeps the window-level type-to-search in SearchBox out of it
      editJump(action.buffer);
      return;
    }
    if (action.kind === "commit") {
      // Only while text is typed; otherwise Enter keeps whatever it normally does.
      e.preventDefault();
      e.stopPropagation();
      commitJump();
      return;
    }
    if (action.kind === "cancel") {
      e.preventDefault();
      e.stopPropagation();
      endJump();
      return;
    }
    const i = props.contacts.findIndex((c) => contactKey(c) === props.selectedId);
    let j: number;
    if (e.key === "ArrowDown") j = Math.min(props.contacts.length - 1, i + 1);
    else if (e.key === "ArrowUp") j = Math.max(0, i < 0 ? 0 : i - 1);
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = props.contacts.length - 1;
    else return;
    e.preventDefault();
    endJump();
    if (j !== i) props.onSelect(contactKey(props.contacts[j]));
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
            {!jump.miss && <span className="jump-enter" title="Press Enter to jump">↵</span>}
          </span>
        )}
      </th>
    );
  };

  return (
    <div className="table-wrap" id="contact-table" tabIndex={0} onKeyDown={onKeyDown} onBlur={endJump}>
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
              key={contactKey(c)}
              className={`${i % 2 ? "odd" : "even"} ${props.selectedId === contactKey(c) ? "selected" : ""}`}
              onClick={(e) => onRowClick(e, contactKey(c))}
              title={c.snippet ?? undefined}
            >
              <td className="num">{c.row_num ?? i + 1}</td>
              <td data-col="company">
                {c.company}
                {c.is_conflict_copy && <span className="tag">conflict copy</span>}
                <VaultBadge c={c} />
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
        <li key={contactKey(c)}>
          <button onClick={() => props.onSelect(contactKey(c))}>
            <span className="ml-main">
              <span className="ml-name">{c.display_name || "(no name)"}</span>
              {c.company && c.display_name !== c.company && <span className="ml-sub">{c.company}</span>}
              {c.snippet && <span className="ml-snippet">{c.snippet}</span>}
            </span>
            <VaultBadge c={c} />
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
