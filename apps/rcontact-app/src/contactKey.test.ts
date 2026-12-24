// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { contactKey, parseContactKey } from "./types.ts";

test("contact keys keep two vaults from colliding on the same contact id", () => {
  const a = contactKey({ id: "same-id", vault_id: "vault-personal" });
  const b = contactKey({ id: "same-id", vault_id: "vault-company" });
  assert.notEqual(a, b);
  assert.deepEqual(parseContactKey(a), { vaultId: "vault-personal", id: "same-id" });
  assert.deepEqual(parseContactKey(b), { vaultId: "vault-company", id: "same-id" });
});

test("a bare contact id still parses when no vault is attached", () => {
  assert.equal(contactKey({ id: "abc" }), "abc");
  assert.deepEqual(parseContactKey("abc"), { vaultId: null, id: "abc" });
});
