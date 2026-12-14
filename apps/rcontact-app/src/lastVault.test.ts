// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { findLastVault, loadLastVault, pickInitialVault, saveLastVault } from "./lastVault.ts";
import type { VaultFile } from "./types";

const f = (path: string, vault_id: string | null = null): VaultFile => ({
  path,
  file_name: path.split("/").pop() ?? path,
  label: path,
  vault_id,
});
const files = [f("/v/Alpha.vault", "id-a"), f("/v/Beta.vault", "id-b"), f("/v/Gamma.vault", "id-c")];

function memStore() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), raw: m };
}

test("saves and loads only id and path", () => {
  const s = memStore();
  saveLastVault({ path: "/v/Beta.vault", vault_id: "id-b" }, s);
  assert.deepEqual(loadLastVault(s), { vault_id: "id-b", path: "/v/Beta.vault" });
  assert.deepEqual(JSON.parse([...s.raw.values()][0]), { vault_id: "id-b", path: "/v/Beta.vault" });
});

test("nothing saved, or corrupt data, means nothing remembered", () => {
  const s = memStore();
  assert.equal(loadLastVault(s), null);
  s.setItem("rcontact.lastVault", "{not json");
  assert.equal(loadLastVault(s), null);
  s.setItem("rcontact.lastVault", JSON.stringify({ vault_id: 3 }));
  assert.equal(loadLastVault(s), null);
  assert.equal(loadLastVault(null), null);
});

test("finds the remembered vault by id even if the file was renamed or moved", () => {
  assert.equal(findLastVault(files, { vault_id: "id-c", path: "/old/Gamma.vault" })?.path, "/v/Gamma.vault");
});

test("falls back to the path, ignoring Windows path spelling", () => {
  assert.equal(findLastVault(files, { vault_id: null, path: "/v/Beta.vault" })?.path, "/v/Beta.vault");
  const win = [f("C:\\Users\\x\\A.vault"), f("C:\\Users\\x\\B.vault")];
  assert.equal(findLastVault(win, { vault_id: null, path: "c:/users/x/b.vault" })?.path, "C:\\Users\\x\\B.vault");
});

test("launch: selects the last opened vault", () => {
  assert.equal(pickInitialVault(files, null, { vault_id: "id-b", path: "/v/Beta.vault" }), "/v/Beta.vault");
});

test("launch: remembered vault gone, or nothing remembered, uses the first vault", () => {
  assert.equal(pickInitialVault(files, null, { vault_id: "id-x", path: "/v/Gone.vault" }), "/v/Alpha.vault");
  assert.equal(pickInitialVault(files, null, null), "/v/Alpha.vault");
  assert.equal(pickInitialVault([], null, { vault_id: "id-b", path: "/v/Beta.vault" }), "");
});

test("after a lock or switch, the requested vault wins over the remembered one", () => {
  assert.equal(pickInitialVault(files, "/v/Gamma.vault", { vault_id: "id-b", path: "/v/Beta.vault" }), "/v/Gamma.vault");
});

test("a requested vault that no longer exists falls back to the remembered one, then the first", () => {
  assert.equal(pickInitialVault(files, "/v/Gone.vault", { vault_id: "id-b", path: "/v/Beta.vault" }), "/v/Beta.vault");
  assert.equal(pickInitialVault(files, "/v/Gone.vault", null), "/v/Alpha.vault");
});
