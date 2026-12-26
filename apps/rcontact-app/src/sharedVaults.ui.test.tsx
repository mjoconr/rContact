// Run with: npm test (bundled by test-tsx.mjs)
import assert from "node:assert/strict";
import { test } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { SharedVaultsPanel } from "./components/SharedVaults.tsx";
import { linkedVaultStatus, linkedVaultStatusLabel } from "./sharedVaultStatus.ts";
import type { VaultInfo } from "./types.ts";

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
  linked_vaults: [
    {
      vault_id: "company",
      name: "Company Vault",
      unlocked: true,
      sync_role: "owner",
      has_sync: true,
      server_url: "https://sync.example.com",
      has_token: true,
      contact_count: 4,
    },
    {
      vault_id: "paused",
      name: "Paused Vault",
      unlocked: false,
      sync_role: "member",
    },
  ],
  link_notices: [
    {
      target_vault_id: "paused",
      display_name: "Paused Vault",
      problem: "unlock_failed",
      message: "This link was paused because the key changed. Unlink and rejoin with the current invite and passphrase.",
    },
  ],
};

test("a linked vault card shows exactly one status", () => {
  assert.equal(linkedVaultStatus(vault.linked_vaults![0]), "unlocked");
  assert.equal(linkedVaultStatusLabel("unlocked"), "Unlocked");
  assert.equal(linkedVaultStatus(vault.linked_vaults![1], vault.link_notices![0]), "needs_reunlock");
  assert.equal(linkedVaultStatusLabel("needs_reunlock"), "Needs re-unlock");
  const html = renderToStaticMarkup(
    <SharedVaultsPanel vault={vault} notify={() => {}} onVaultUpdated={() => {}} onMainWiped={() => {}} />,
  );
  assert.match(html, /Linked shared vaults/);
  assert.match(html, /Company Vault/);
  assert.match(html, /Unlocked/);
  assert.match(html, /Needs re-unlock/);
  assert.match(html, /Vault ID company/);
  assert.match(html, /Token: Owner · sync.example.com/);
  assert.match(html, /4 contacts in this vault/);
  assert.match(html, /Unlink/);
  assert.match(html, /Members/);
  assert.match(html, /Invite/);
  const paused = html.slice(html.indexOf("Paused Vault"));
  assert.match(paused, /Needs re-unlock/);
  assert.doesNotMatch(paused, /Unlocked/);
  assert.match(paused, /This link was paused because the key changed/);
});

test("missing linked vaults show Missing on this device, not Unlocked", () => {
  const missing: VaultInfo = {
    ...vault,
    linked_vaults: [{ vault_id: "gone", name: "Gone Vault", unlocked: false }],
    link_notices: [
      {
        target_vault_id: "gone",
        display_name: "Gone Vault",
        problem: "missing_file",
        message: "Gone Vault is not on this device.",
      },
    ],
  };
  assert.equal(linkedVaultStatus(missing.linked_vaults![0], missing.link_notices![0]), "missing");
  const html = renderToStaticMarkup(
    <SharedVaultsPanel vault={missing} notify={() => {}} onVaultUpdated={() => {}} onMainWiped={() => {}} />,
  );
  assert.match(html, /Missing on this device/);
  assert.doesNotMatch(html, />Unlocked</);
});
