import { useEffect, type ReactNode } from "react";
import type { ContactSummary } from "../types";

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
  // The list is focusable, so clicking a row puts the keyboard on it: ↑ / ↓ / Home / End move the
  // selection, and typing anything starts a search (see SearchBox).
  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget || e.ctrlKey || e.metaKey || e.altKey || props.contacts.length === 0) return;
    const i = props.contacts.findIndex((c) => c.id === props.selectedId);
    let j: number;
    if (e.key === "ArrowDown") j = Math.min(props.contacts.length - 1, i + 1);
    else if (e.key === "ArrowUp") j = Math.max(0, i < 0 ? 0 : i - 1);
    else if (e.key === "Home") j = 0;
    else if (e.key === "End") j = props.contacts.length - 1;
    else return;
    e.preventDefault();
    if (j !== i) props.onSelect(props.contacts[j].id);
  };
  return (
    <div className="table-wrap" id="contact-table" tabIndex={0} onKeyDown={onKeyDown}>
      <table className="contacts">
        <thead>
          <tr>
            <th className="num">#</th>
            <th>Company</th>
            <th>Last</th>
            <th>First</th>
            <th className="badge-col" aria-label="Logins" />
          </tr>
        </thead>
        <tbody>
          {props.contacts.map((c, i) => (
            <tr
              key={c.id}
              className={`${i % 2 ? "odd" : "even"} ${props.selectedId === c.id ? "selected" : ""}`}
              onClick={() => props.onSelect(c.id)}
              title={c.snippet ?? undefined}
            >
              <td className="num">{c.row_num ?? i + 1}</td>
              <td>
                {c.company}
                {c.is_conflict_copy && <span className="tag">conflict copy</span>}
              </td>
              <td>{c.last_name}</td>
              <td>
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
