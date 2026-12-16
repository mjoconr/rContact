// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { clearLastVault, loadLastVault, migrateLastVault, pickInitialVault } from "./lastVault.ts";
import type { VaultFile } from "./types";

const f = (path: string, vault_id: string | null = null): VaultFile => ({
  path,
  file_name: path.split("/").pop() ?? path,
  label: path,
  vault_id,
});
const files = [f("/v/Alpha.vault", "id-a"), f("/v/Beta.vault", "id-b"), f("/v/Gamma.vault", "id-c")];
const KEY = "rcontact.lastVault";

function memStore() {
  const m = new Map<string, string>();
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
    raw: m,
  };
}

test("reads the 1.0.5 value (id and path only)", () => {
  const s = memStore();
  s.setItem(KEY, JSON.stringify({ vault_id: "id-b", path: "/v/Beta.vault" }));
  assert.deepEqual(loadLastVault(s), { vault_id: "id-b", path: "/v/Beta.vault" });
  clearLastVault(s);
  assert.equal(loadLastVault(s), null);
});

test("nothing saved, or corrupt data, means nothing remembered", () => {
  const s = memStore();
  assert.equal(loadLastVault(s), null);
  s.setItem(KEY, "{not json");
  assert.equal(loadLastVault(s), null);
  s.setItem(KEY, JSON.stringify({ vault_id: 3 }));
  assert.equal(loadLastVault(s), null);
  assert.equal(loadLastVault(null), null);
});

test("migration hands the 1.0.5 value to the vault list once, then forgets it", async () => {
  const s = memStore();
  s.setItem(KEY, JSON.stringify({ vault_id: "id-c", path: "/old/Gamma.vault" }));
  const calls: [string, string | null][] = [];
  const adopt = async (path: string, id: string | null) => {
    calls.push([path, id]);
    return "/v/Gamma.vault";
  };
  assert.equal(await migrateLastVault(adopt, s), "/v/Gamma.vault");
  assert.deepEqual(calls, [["/old/Gamma.vault", "id-c"]]);
  assert.equal(s.getItem(KEY), null);
  // Second launch: nothing left to hand over.
  assert.equal(await migrateLastVault(adopt, s), undefined);
  assert.equal(calls.length, 1);
});

test("a failed hand-over keeps the value so it is tried again", async () => {
  const s = memStore();
  s.setItem(KEY, JSON.stringify({ vault_id: null, path: "/v/Beta.vault" }));
  const failing = async () => {
    throw new Error("backend not ready");
  };
  assert.equal(await migrateLastVault(failing, s), undefined);
  assert.notEqual(s.getItem(KEY), null);
});

test("launch: selects the last opened vault from the vault list", () => {
  assert.equal(pickInitialVault(files, null, "/v/Beta.vault"), "/v/Beta.vault");
});

test("launch: last vault gone (deleted or removed from the list) uses the first vault", () => {
  assert.equal(pickInitialVault(files, null, "/v/Gone.vault"), "/v/Alpha.vault");
  assert.equal(pickInitialVault(files, null, null), "/v/Alpha.vault");
  assert.equal(pickInitialVault([], null, "/v/Beta.vault"), "");
});

test("matches the last vault whatever the Windows path spelling", () => {
  const win = [f("C:\\Users\\x\\A.vault"), f("C:\\Users\\x\\B.vault")];
  assert.equal(pickInitialVault(win, null, "c:/users/x/b.vault"), "C:\\Users\\x\\B.vault");
});

test("after a lock or switch, the requested vault wins over the last opened one", () => {
  assert.equal(pickInitialVault(files, "/v/Gamma.vault", "/v/Beta.vault"), "/v/Gamma.vault");
});

test("a requested vault that no longer exists falls back to the last opened one, then the first", () => {
  assert.equal(pickInitialVault(files, "/v/Gone.vault", "/v/Beta.vault"), "/v/Beta.vault");
  assert.equal(pickInitialVault(files, "/v/Gone.vault", null), "/v/Alpha.vault");
});
