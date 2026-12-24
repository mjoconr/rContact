import { useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import type { Contact, CredentialSuggestion, LabeledValue, NoteScan, VaultInfo } from "../types";
import { emptyAddress, isMaskedPassword } from "../types";
import { maskSecrets } from "../hooks";
import { AddressEditor, Field, LabeledList } from "./Field";
import { AddressLookup } from "./AddressLookup";
import { LoginsTab } from "./LoginsTab";

export const TABS = ["Overview", "Record", "Logins", "Address", "Phone", "Email", "Notes"] as const;
export type Tab = (typeof TABS)[number];

const PHONE_LABELS = ["Office", "Home", "FAX", "Mobile", "Pager", "Other", "PC", "Car Phone"];
const EMAIL_LABELS = ["Internet", "Compuserve", "AOL", "MSN", "Email"];
const ADDRESS_LABELS = ["Main", "Office", "Home", "Shipping", "Postal Address"];

function getLabeled(list: LabeledValue[], label: string): string {
  return list.find((p) => p.label.toLowerCase() === label.toLowerCase())?.value ?? "";
}

function setLabeled(list: LabeledValue[], label: string, value: string): LabeledValue[] {
  const i = list.findIndex((p) => p.label.toLowerCase() === label.toLowerCase());
  if (i < 0) return value ? [...list, { label, value }] : list;
  if (!value) return list.filter((_, j) => j !== i);
  return list.map((p, j) => (j === i ? { ...p, value } : p));
}

function RecordTab(props: { d: Contact; set: (p: Partial<Contact>) => void; secrets: string[]; goNotes: () => void }) {
  const { d, set } = props;
  const primaryIsOffice = !d.phone_type || d.phone_type.toLowerCase() === "office";
  const office = primaryIsOffice ? d.phone : getLabeled(d.phones, "Office");
  const setOffice = (v: string) => (primaryIsOffice ? set({ phone: v }) : set({ phones: setLabeled(d.phones, "Office", v) }));
  const phoneFor = (label: string) =>
    d.phone_type.toLowerCase() === label.toLowerCase() ? d.phone : getLabeled(d.phones, label);
  const setPhoneFor = (label: string, v: string) =>
    d.phone_type.toLowerCase() === label.toLowerCase() ? set({ phone: v }) : set({ phones: setLabeled(d.phones, label, v) });
  const notes = [d.note1, d.note2].filter(Boolean).join("\n—\n");
  return (
    <div className="record-card">
      <div className="card-section">
        <Field spellCheck autoCorrect="on" label="Company" value={d.company} onChange={(v) => set({ company: v })} wide />
        <div className="name-row">
          <Field label="Prefix" value={d.prefix} onChange={(v) => set({ prefix: v })} />
          <Field label="First" value={d.first_name} onChange={(v) => set({ first_name: v })} />
          <Field label="Middle" value={d.middle_name} onChange={(v) => set({ middle_name: v })} />
          <Field label="Last" value={d.last_name} onChange={(v) => set({ last_name: v })} />
          <Field label="Suffix" value={d.suffix} onChange={(v) => set({ suffix: v })} />
        </div>
        <div className="grid2">
          <Field spellCheck autoCorrect="on" label="Title" value={d.title} onChange={(v) => set({ title: v })} />
          <Field spellCheck autoCorrect="on" label="Department" value={d.department} onChange={(v) => set({ department: v })} />
        </div>
      </div>
      <div className="card-columns">
        <div className="card-section">
          <AddressLookup heading={<h3>Primary Address</h3>} address={d.address} onApply={(a) => set({ address: a })} />
          <Field spellCheck autoCorrect="on" label="Street" value={d.address.street} onChange={(v) => set({ address: { ...d.address, street: v } })} />
          <div className="grid2">
            <Field spellCheck autoCorrect="on" label="City / Suburb" value={d.address.city} onChange={(v) => set({ address: { ...d.address, city: v } })} />
            <Field label="State" value={d.address.state} onChange={(v) => set({ address: { ...d.address, state: v } })} />
            <Field label="Postcode" value={d.address.zip} onChange={(v) => set({ address: { ...d.address, zip: v } })} />
            <Field spellCheck autoCorrect="on" label="Country" value={d.address.country} onChange={(v) => set({ address: { ...d.address, country: v } })} />
          </div>
        </div>
        <div className="card-section">
          <h3>Phones</h3>
          <div className="grid2">
            <Field label={primaryIsOffice ? `Office${d.phone_ext ? ` (ext ${d.phone_ext})` : ""}` : "Office"} value={office} onChange={setOffice} type="tel" />
            <Field label="Home" value={phoneFor("Home")} onChange={(v) => setPhoneFor("Home", v)} type="tel" />
            <Field label="FAX" value={d.fax} onChange={(v) => set({ fax: v })} type="tel" />
            <Field label="Mobile" value={phoneFor("Mobile")} onChange={(v) => setPhoneFor("Mobile", v)} type="tel" />
          </div>
          <Field
            label="Website"
            value={d.websites[0]?.value ?? ""}
            onChange={(v) =>
              set({ websites: d.websites.length ? d.websites.map((w, i) => (i === 0 ? { ...w, value: v } : w)) : [{ label: "Web Site", value: v }] })
            }
          />
          <Field label="Email" value={d.email} onChange={(v) => set({ email: v })} type="email" />
        </div>
      </div>
      <div className="card-section">
        <Field
          spellCheck autoCorrect="on"
          label="Categories (comma separated)"
          value={d.categories.join(", ")}
          onChange={(v) => set({ categories: v.split(",").map((s) => s.trim()).filter(Boolean) })}
          wide
        />
        <div className="notes-preview" onClick={props.goNotes} role="button" tabIndex={0}>
          <span className="field-label">Notes</span>
          <pre>{notes ? maskSecrets(notes, props.secrets) : <span className="muted">No notes</span>}</pre>
        </div>
      </div>
    </div>
  );
}

interface OverviewRow {
  key: string;
  label: string;
  value: string;
  tab: Tab;
}

/**
 * Overview: every populated field of a contact on one scannable page.
 * Each row knows which edit tab owns it, so tapping/clicking a row jumps
 * straight there. The legacy METZ contact id is kept in the data but never shown.
 */
function overviewRows(d: Contact, vault: VaultInfo, secrets: string[]): OverviewRow[] {
  const rows: OverviewRow[] = [];
  const add = (key: string, label: string, value: string | undefined | null, tab: Tab) => {
    if (value && value.trim()) rows.push({ key, label, value, tab });
  };
  add("salutation", "Salutation", d.salutation, "Record");
  add("prefix", "Prefix", d.prefix, "Record");
  add("first", "First name", d.first_name, "Record");
  add("middle", "Middle name", d.middle_name, "Record");
  add("last", "Last name", d.last_name, "Record");
  add("suffix", "Suffix", d.suffix, "Record");
  add("title", "Title", d.title, "Record");
  add("company", "Company", d.company, "Record");
  add("department", "Department", d.department, "Record");
  const primaryAddr = [d.address.street, d.address.city, d.address.state, d.address.zip, d.address.country];
  if (primaryAddr.some((v) => v && v.trim())) {
    add("street", "Street", d.address.street, "Address");
    add("city", "City", d.address.city, "Address");
    add("state", "State", d.address.state, "Address");
    add("zip", "Postcode", d.address.zip, "Address");
    add("country", "Country", d.address.country, "Address");
  }
  d.addresses.forEach((a, i) =>
    add(`addr-${i}`, `Address: ${a.label}`, [a.street, a.city, a.state, a.zip, a.country].filter(Boolean).join(", "), "Address"),
  );
  add("phone", `Phone (${d.phone_type || "Office"})`, d.phone, "Phone");
  add("ext", "Phone ext", d.phone_ext, "Phone");
  add("fax", "FAX", d.fax, "Phone");
  d.phones.forEach((p, i) => add(`phone-${i}`, `Phone: ${p.label}`, p.ext ? `${p.value} ext ${p.ext}` : p.value, "Phone"));
  add("email", `Email (${d.email_type || "Internet"})`, d.email, "Email");
  d.emails.forEach((p, i) => add(`email-${i}`, `Email: ${p.label}`, p.value, "Email"));
  d.websites.forEach((p, i) => add(`web-${i}`, `Web: ${p.label}`, p.value, "Email"));
  d.dates.forEach((p, i) => add(`date-${i}`, p.label || "Date", p.value, "Email"));
  add("note1", "Note 1", maskSecrets(d.note1, secrets), "Notes");
  add("note2", "Note 2", maskSecrets(d.note2, secrets), "Notes");
  d.custom.forEach((c, i) => add(`custom-${i}`, vault.custom_labels[i] || `Custom${i + 1}`, c, "Notes"));
  if (d.call_log.length > 0) add("calllog", "Call log", `${d.call_log.length} ${d.call_log.length === 1 ? "entry" : "entries"}`, "Notes");
  if (d.credentials.length > 0) {
    const n = d.credentials.length;
    const titles = d.credentials.map((c) => c.label || c.url || c.username).filter(Boolean);
    add("logins", "Logins", `${n} saved${titles.length ? `: ${titles.join(", ")}` : ""} — tap to view`, "Logins");
  }
  add("categories", "Categories", d.categories.join(", "), "Record");
  d.extra_fields.forEach((p, i) => add(`extra-${i}`, p.label, p.value, "Record"));
  add("created", "Created", [d.created, d.created_by].filter(Boolean).join(" by "), "Record");
  add("modified", "Modified", [d.modified, d.modified_by].filter(Boolean).join(" by "), "Record");
  return rows;
}

function OverviewTab(props: { d: Contact; vault: VaultInfo; secrets: string[]; goTab: (t: Tab) => void }) {
  const rows = overviewRows(props.d, props.vault, props.secrets);
  // A plain click/tap jumps to the edit tab; a drag that selected text is left alone so it can be copied.
  const activate = (tab: Tab) => () => {
    if (window.getSelection()?.toString()) return;
    props.goTab(tab);
  };
  const onKey = (tab: Tab) => (e: ReactKeyboardEvent) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      props.goTab(tab);
    }
  };
  if (rows.length === 0) {
    return (
      <div className="overview-empty">
        <p className="muted">This contact has no details yet.</p>
        <button className="primary" onClick={() => props.goTab("Record")}>
          Edit Record
        </button>
      </div>
    );
  }
  return (
    <table className="all-fields overview">
      <tbody>
        {rows.map((r) => (
          <tr
            key={r.key}
            className="overview-row"
            role="button"
            tabIndex={0}
            aria-label={`Edit ${r.label}`}
            title={`Edit ${r.label}`}
            onClick={activate(r.tab)}
            onKeyDown={onKey(r.tab)}
            data-target={r.tab}
          >
            <th scope="row">{r.label}</th>
            <td>{r.value}</td>
            <td className="overview-chevron" aria-hidden="true">
              ›
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/**
 * Notes tab: Note 1 / Note 2 stretch to fill the available height. An empty note
 * that isn't being edited shrinks to a compact box so the other note gets the room;
 * clicking into it gives it breathing room again.
 *
 * The Custom1-4 fields only take room when they are needed: with none of them filled
 * they fold into one small "+ Custom fields" line, so the notes get the height. Once
 * any custom field has data, the filled ones stay visible and the empty ones hide
 * behind a "+ Add custom field" link. Either link shows all four for editing.
 */
function NotesTab(props: {
  d: Contact;
  set: (p: Partial<Contact>) => void;
  vault: VaultInfo;
  flagged: boolean;
  goLogins: () => void;
}) {
  const { d, set } = props;
  const [focus, setFocus] = useState<"note1" | "note2" | null>(null);
  const [customExpanded, setCustomExpanded] = useState(false);
  const customValue = (i: number) => d.custom[i] ?? "";
  const customLabel = (i: number) => props.vault.custom_labels[i] || `Custom${i + 1}`;
  const filledCustom = [0, 1, 2, 3].filter((i) => customValue(i).trim().length > 0);
  const setCustom = (i: number, v: string) => {
    const custom = [...d.custom];
    while (custom.length < 4) custom.push("");
    custom[i] = v;
    set({ custom });
  };
  const has1 = d.note1.trim().length > 0;
  const has2 = d.note2.trim().length > 0;
  const sizeClass = (which: "note1" | "note2") => {
    const mine = which === "note1" ? has1 : has2;
    const other = which === "note1" ? has2 : has1;
    if (mine === other) return "note-even"; // both filled or both empty: share evenly
    if (mine) return "note-grow";
    return focus === which ? "note-focused" : "note-compact";
  };
  const blur = (which: "note1" | "note2") => () => setFocus((f) => (f === which ? null : f));
  return (
    <div className="notes-tab">
      {props.flagged && (
        <p className="banner warn">
          🔑 These notes look like they contain a password. Use the <button className="link" onClick={props.goLogins}>Logins tab</button> to store it securely.
        </p>
      )}
      <Field
        label="Note 1"
        value={d.note1}
        onChange={(v) => set({ note1: v })}
        multiline
        wide
        className={`note-field ${sizeClass("note1")}`}
        onFocus={() => setFocus("note1")}
        onBlur={blur("note1")}
      />
      <Field
        label="Note 2"
        value={d.note2}
        onChange={(v) => set({ note2: v })}
        multiline
        wide
        className={`note-field ${sizeClass("note2")}`}
        onFocus={() => setFocus("note2")}
        onBlur={blur("note2")}
      />
      {customExpanded ? (
        <div className="grid2 notes-custom">
          {[0, 1, 2, 3].map((i) => (
            <Field key={i} spellCheck autoCorrect="on" label={customLabel(i)} value={customValue(i)} onChange={(v) => setCustom(i, v)} />
          ))}
        </div>
      ) : filledCustom.length > 0 ? (
        <div className="notes-custom notes-custom-filled">
          <div className="grid2">
            {filledCustom.map((i) => (
              <Field key={i} spellCheck autoCorrect="on" label={customLabel(i)} value={customValue(i)} onChange={(v) => setCustom(i, v)} />
            ))}
          </div>
          {filledCustom.length < 4 && (
            <button type="button" className="link notes-custom-toggle" onClick={() => setCustomExpanded(true)}>
              + Add custom field
            </button>
          )}
        </div>
      ) : (
        <button type="button" className="link notes-custom-toggle notes-custom-empty" onClick={() => setCustomExpanded(true)}>
          + Custom fields
        </button>
      )}
      {d.call_log.length > 0 && (
        <div className="notes-call-log">
          <h3>Call log</h3>
          <table className="all-fields">
            <thead>
              <tr>
                <th>Scheduled</th>
                <th>Type</th>
                <th>By</th>
                <th>Notes</th>
              </tr>
            </thead>
            <tbody>
              {d.call_log.map((c, i) => (
                <tr key={i}>
                  <td>{c.scheduled}</td>
                  <td>{c.contact_type}</td>
                  <td>{c.contact_by}</td>
                  <td>{c.notes}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

export function ContactDetail(props: {
  vault: VaultInfo;
  draft: Contact;
  setDraft: (c: Contact) => void;
  scan: NoteScan | null;
  tab: Tab;
  setTab: (t: Tab) => void;
  isNew: boolean;
  dirty: boolean;
  onExtract: (s: CredentialSuggestion) => Promise<void>;
  onCleanMoved: () => Promise<void>;
  notify: (m: string) => void;
}) {
  const d = props.draft;
  const warn = !!props.scan?.flagged || (!props.isNew && (props.scan?.already_moved ?? 0) > 0);
  const set = (p: Partial<Contact>) => props.setDraft({ ...d, ...p });
  const secrets = [
    ...(props.scan?.suggestions.map((s) => s.password) ?? []),
    // Saved passwords arrive masked (they never reach the web view), so only typed ones can be hidden here.
    ...d.credentials.map((c) => c.password).filter((p) => p.length >= 4 && !isMaskedPassword(p)),
  ];
  return (
    <>
      <div className="tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t}
            role="tab"
            aria-selected={props.tab === t}
            className={props.tab === t ? "active" : ""}
            onClick={() => props.setTab(t)}
          >
            {t}
            {t === "Logins" && (d.credentials.length > 0 || warn) && (
              <span className={`tab-badge ${warn ? "warn" : ""}`}>
                {warn ? "!" : d.credentials.length}
              </span>
            )}
          </button>
        ))}
      </div>
      <div className={`tab-body${props.tab === "Notes" ? " tab-notes" : ""}`}>
        {props.isNew && (props.vault.linked_vaults ?? []).some((v) => v.unlocked) && (
          <label className="field vault-picker">
            <span className="field-label">Save into</span>
            <select
              value={d.vault_id || props.vault.vault_id}
              onChange={(e) => set({ vault_id: e.target.value })}
              aria-label="Vault to save this contact into"
            >
              <option value={props.vault.vault_id}>{props.vault.name}</option>
              {(props.vault.linked_vaults ?? [])
                .filter((v) => v.unlocked)
                .map((v) => (
                  <option key={v.vault_id} value={v.vault_id}>
                    {v.name}
                  </option>
                ))}
            </select>
          </label>
        )}
        {!props.isNew && d.vault_id && d.vault_id !== props.vault.vault_id && (
          <p className="hint">
            This contact lives in{" "}
            <strong>
              {(props.vault.linked_vaults ?? []).find((v) => v.vault_id === d.vault_id)?.name || "a linked vault"}
            </strong>
            . Edits are saved there.
          </p>
        )}
        {d.conflict_of && (
          <p className="banner info">
            This is a copy kept after the same contact was changed on two devices at once. Compare it with the original,
            keep what you need, then delete this copy.
          </p>
        )}
        {props.tab === "Record" && <RecordTab d={d} set={set} secrets={secrets} goNotes={() => props.setTab("Notes")} />}
        {props.tab === "Logins" && (
          <LoginsTab
            draft={d}
            setDraft={props.setDraft}
            scan={props.scan}
            isNew={props.isNew}
            dirty={props.dirty}
            onExtract={props.onExtract}
            onCleanMoved={props.onCleanMoved}
            notify={props.notify}
          />
        )}
        {props.tab === "Address" && (
          <div>
            <AddressEditor address={d.address} onChange={(a) => set({ address: a })} />
            {d.addresses.map((a, i) => (
              <AddressEditor
                key={i}
                address={a}
                onChange={(na) => set({ addresses: d.addresses.map((x, j) => (j === i ? na : x)) })}
                onRemove={() => set({ addresses: d.addresses.filter((_, j) => j !== i) })}
              />
            ))}
            <button onClick={() => set({ addresses: [...d.addresses, emptyAddress(ADDRESS_LABELS[2])] })}>+ Add Address</button>
          </div>
        )}
        {props.tab === "Phone" && (
          <div>
            <div className="grid2">
              <Field label={`Main phone (${d.phone_type || "Office"})`} value={d.phone} onChange={(v) => set({ phone: v })} type="tel" />
              <Field label="Ext" value={d.phone_ext} onChange={(v) => set({ phone_ext: v })} />
              <Field label="FAX" value={d.fax} onChange={(v) => set({ fax: v })} type="tel" />
            </div>
            <LabeledList title="Other numbers" items={d.phones} labels={PHONE_LABELS} onChange={(phones) => set({ phones })} showExt inputMode="tel" />
          </div>
        )}
        {props.tab === "Email" && (
          <div>
            <Field label={`Main email (${d.email_type || "Internet"})`} value={d.email} onChange={(v) => set({ email: v })} type="email" />
            <LabeledList title="Other email" items={d.emails} labels={EMAIL_LABELS} onChange={(emails) => set({ emails })} inputMode="email" />
            <LabeledList title="Web sites" items={d.websites} labels={["Web Site", "WWW Page"]} onChange={(websites) => set({ websites })} inputMode="url" />
            <LabeledList title="Dates" items={d.dates} labels={["Birthday", "Anniversary"]} onChange={(dates) => set({ dates })} />
          </div>
        )}
        {props.tab === "Notes" && (
          <NotesTab
            key={d.id}
            d={d}
            set={set}
            vault={props.vault}
            flagged={!!props.scan?.flagged}
            goLogins={() => props.setTab("Logins")}
          />
        )}
        {props.tab === "Overview" && <OverviewTab d={d} vault={props.vault} secrets={secrets} goTab={props.setTab} />}
      </div>
    </>
  );
}
