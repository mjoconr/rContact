// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { MANAGE_VAULTS, NEW_VAULT, OPEN_VAULT, vaultMenu, vaultMenuAction } from "./vaultMenu.ts";
import type { VaultFile } from "./types";

const f = (path: string, label: string, vault_id: string, hidden = false): VaultFile => ({
  path,
  file_name: path.split("/").pop() ?? path,
  label,
  vault_id,
  hidden,
});
const vaults = [f("/v/a.vault", "Alpha", "id-a"), f("/v/b.vault", "Beta", "id-b"), f("/v/c.vault", "Gamma", "id-c", true)];
const open = { path: "/v/b.vault", vault_id: "id-b", name: "Beta Renamed" };

test("lists the shown vaults, a separator, then New / Open Existing / Manage", () => {
  const m = vaultMenu(vaults, open, true);
  assert.equal(m.value, "/v/b.vault");
  assert.deepEqual(
    m.options.map((o) => o.label),
    ["Alpha", "Beta Renamed", "──────────", "＋ New Vault…", "📂 Open Existing Vault…", "Manage Vaults…"],
  );
  assert.equal(m.options[2].disabled, true);
});

test("removed vaults are not in the menu", () => {
  const m = vaultMenu(vaults, open, true);
  assert.ok(!m.options.some((o) => o.value === "/v/c.vault"));
});

test("phones and tablets get no Open Existing Vault", () => {
  const m = vaultMenu(vaults, open, false);
  assert.ok(!m.options.some((o) => o.value === OPEN_VAULT));
  assert.ok(m.options.some((o) => o.value === NEW_VAULT));
  assert.ok(m.options.some((o) => o.value === MANAGE_VAULTS));
});

test("the open vault is found by id when its path is spelled differently", () => {
  const m = vaultMenu(vaults, { path: "/other/spelling/b.vault", vault_id: "id-b", name: "Beta" }, true);
  assert.equal(m.value, "/v/b.vault");
  assert.equal(m.options.filter((o) => o.label === "Beta").length, 1);
});

test("the open vault still shows before the list has loaded", () => {
  const m = vaultMenu([], open, true);
  assert.equal(m.value, "/v/b.vault");
  assert.equal(m.options[0].label, "Beta Renamed");
});

test("menu actions: switch only to another vault; commands open their dialogs", () => {
  assert.deepEqual(vaultMenuAction("/v/a.vault", "/v/b.vault"), { kind: "switch", path: "/v/a.vault" });
  assert.deepEqual(vaultMenuAction("/v/b.vault", "/v/b.vault"), { kind: "none" });
  assert.deepEqual(vaultMenuAction(NEW_VAULT, "/v/b.vault"), { kind: "new" });
  assert.deepEqual(vaultMenuAction(OPEN_VAULT, "/v/b.vault"), { kind: "open" });
  assert.deepEqual(vaultMenuAction(MANAGE_VAULTS, "/v/b.vault"), { kind: "manage" });
  assert.deepEqual(vaultMenuAction("__sep__", "/v/b.vault"), { kind: "none" });
});
