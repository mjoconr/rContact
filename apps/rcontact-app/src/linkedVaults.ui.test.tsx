// Run with: npm test (bundled by test-tsx.mjs)
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { ContactTable, MobileList } from "./components/ContactList.tsx";
import { ContactDetail } from "./components/ContactDetail.tsx";
import { MoveDialog } from "./components/Dialogs.tsx";
import { VaultManager } from "./components/Vaults.tsx";
import { contactKey, newContact, type ContactSummary, type VaultInfo } from "./types.ts";

function summary(p: Partial<ContactSummary> & Pick<ContactSummary, "id" | "company">): ContactSummary {
  return {
    row_num: 1,
    last_name: "",
    first_name: "",
    display_name: p.company,
    letter: p.company[0]?.toUpperCase() ?? "#",
    phone: "",
    has_logins: false,
    login_count: 0,
    flagged_notes: false,
    is_conflict_copy: false,
    shared_count: 0,
    deleted_at: null,
    snippet: null,
    ...p,
  };
}

const personal = summary({ id: "p1", company: "Home Co", last_name: "Baker", first_name: "Bob", vault_id: "personal" });
const shared = summary({
  id: "c1",
  company: "Acme",
  last_name: "Nguyen",
  first_name: "Alice",
  display_name: "Alice Nguyen",
  vault_id: "company",
  vault_name: "Company Vault",
  linked: true,
});

const vault: VaultInfo = {
  path: "/demo/personal.vault",
  vault_id: "personal",
  name: "Personal",
  custom_labels: ["Custom1", "Custom2", "Custom3", "Custom4"],
  contact_count: 2,
  trash_count: 0,
  has_sync: false,
  sync_rejected: 0,
  quarantined: [],
  linked_vaults: [{ vault_id: "company", name: "Company Vault", unlocked: true }],
  link_notices: [],
};

test("combined list shows a vault badge on contacts that live in a linked vault", () => {
  const html = renderToStaticMarkup(
    <ContactTable contacts={[shared, personal]} selectedId={contactKey(shared)} onSelect={() => {}} />,
  );
  assert.match(html, /Company Vault/);
  assert.match(html, /vault-badge/);
  assert.match(html, /Acme/);
  assert.match(html, /Home Co/);
  const mobile = renderToStaticMarkup(<MobileList contacts={[shared, personal]} onSelect={() => {}} />);
  assert.match(mobile, /Company Vault/);
});

test("quick search across the combined list can land on a linked contact", () => {
  const html = renderToStaticMarkup(
    <ContactTable contacts={[shared, personal]} selectedId={contactKey(personal)} onSelect={() => {}} />,
  );
  assert.match(html, /Alice/);
  assert.equal(contactKey(shared), "company:c1");
});

test("a new contact offers a vault picker when a linked vault is unlocked", () => {
  const draft = { ...newContact(), vault_id: "personal" };
  const html = renderToStaticMarkup(
    <ContactDetail
      vault={vault}
      draft={draft}
      setDraft={() => {}}
      scan={null}
      tab="Record"
      setTab={() => {}}
      isNew
      dirty={false}
      onExtract={async () => {}}
      onCleanMoved={async () => {}}
      notify={() => {}}
    />,
  );
  assert.match(html, /Save into/);
  assert.match(html, /Personal/);
  assert.match(html, /Company Vault/);
});

test("opening a linked contact says which vault it lives in", () => {
  const draft = { ...newContact(), id: "c1", vault_id: "company", company: "Acme" };
  const html = renderToStaticMarkup(
    <ContactDetail
      vault={vault}
      draft={draft}
      setDraft={() => {}}
      scan={null}
      tab="Overview"
      setTab={() => {}}
      isNew={false}
      dirty={false}
      onExtract={async () => {}}
      onCleanMoved={async () => {}}
      notify={() => {}}
    />,
  );
  assert.match(html, /This contact lives in/);
  assert.match(html, /Company Vault/);
});

test("Move dialog opens ready to move a contact into another vault", () => {
  const html = renderToStaticMarkup(
    <MoveDialog contact={{ ...newContact(), id: "p1", company: "Home Co" }} vaultId="personal" onClose={() => {}} onDone={() => {}} />,
  );
  assert.match(html, /Move to another vault/);
  assert.match(html, /Move Contact/);
  assert.match(html, /never shared/);
});

test("Manage Vaults shows linking when a vault is open", () => {
  const html = renderToStaticMarkup(
    <VaultManager
      known={{ vaults: [], last_path: null, open_path: vault.path, folder: "/demo" }}
      reload={async () => null}
      openPath={vault.path}
      openVaultId={vault.vault_id}
      onSwitch={() => {}}
      openVault={vault}
    />,
  );
  assert.match(html, /Linked shared vaults/);
  assert.match(html, /Company Vault/);
  assert.match(html, /Unlink/);
});
