// Run with: npm test   (Node's built-in test runner, no extra dependencies)
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { contactMatches, fieldForColumn, findJumpMatch, jumpKeyAction, nextJumpBuffer } from "./listJump.ts";
import type { ContactSummary } from "./types";

function mk(company: string, first: string, last: string): ContactSummary {
  return {
    id: `${company}|${first}|${last}`,
    row_num: null,
    company,
    last_name: last,
    first_name: first,
    display_name: `${first} ${last}`.trim() || company,
    letter: "",
    phone: "",
    has_logins: false,
    login_count: 0,
    flagged_notes: false,
    is_conflict_copy: false,
    shared_count: 0,
    deleted_at: null,
    snippet: null,
  };
}

const list = [
  mk("Acme Pty Ltd", "", ""),
  mk("", "Anna", "Walker"),
  mk("Woolworths", "Bob", "Brown"),
  mk("Wool Traders", "Wendy", "Smith"),
  mk("Zed Co", "John", "Smithers"),
  mk("Zed Co", "Mary Ann", "O'Neil"),
];

test("quick search walks the combined list, including linked-vault contacts", () => {
  const combined = [
    { ...mk("Acme", "Alice", "Nguyen"), id: "c1", vault_id: "company", vault_name: "Company Vault", linked: true },
    { ...mk("Home Co", "Bob", "Baker"), id: "p1", vault_id: "personal" },
  ];
  assert.equal(findJumpMatch(combined, "company", "ac"), 0);
  assert.equal(findJumpMatch(combined, "name", "nguyen"), 0);
  assert.equal(findJumpMatch(combined, "name", "baker"), 1);
});

test("company field: case-insensitive prefix match, first row in list order", () => {
  assert.equal(findJumpMatch(list, "company", "w"), 2);
  assert.equal(findJumpMatch(list, "company", "WOOL"), 2);
  assert.equal(findJumpMatch(list, "company", "wool t"), 3);
  assert.equal(findJumpMatch(list, "company", "woolw"), 2);
});

test("company field ignores names and does not match substrings", () => {
  assert.equal(findJumpMatch(list, "company", "anna"), -1);
  assert.equal(findJumpMatch(list, "company", "pty"), -1);
  assert.equal(findJumpMatch(list, "company", "ool"), -1);
});

test("name field: first name, last name, and 'first last' / 'last first'", () => {
  assert.equal(findJumpMatch(list, "name", "an"), 1); // first name Anna
  assert.equal(findJumpMatch(list, "name", "walk"), 1); // last name
  assert.equal(findJumpMatch(list, "name", "smith"), 3); // last name Smith, before Smithers
  assert.equal(findJumpMatch(list, "name", "john sm"), 4); // "first last"
  assert.equal(findJumpMatch(list, "name", "o'neil mary"), 5); // "last first"
  assert.equal(findJumpMatch(list, "name", "mary ann"), 5);
});

test("name field ignores company and mid-word text", () => {
  assert.equal(findJumpMatch(list, "name", "acme"), -1);
  assert.equal(findJumpMatch(list, "name", "alker"), -1);
});

test("empty and whitespace-only text matches nothing", () => {
  assert.equal(findJumpMatch(list, "company", ""), -1);
  assert.equal(findJumpMatch(list, "name", "  "), -1);
  assert.equal(contactMatches(list[0], "company", " "), false);
});

test("a missing name part does not produce stray matches", () => {
  assert.equal(findJumpMatch([mk("X", "", "Lee")], "name", " lee"), 0);
  assert.equal(findJumpMatch([mk("X", "Kim", "")], "name", "kim"), 0);
});

test("columns map to fields", () => {
  assert.equal(fieldForColumn("company"), "company");
  assert.equal(fieldForColumn("last"), "name");
  assert.equal(fieldForColumn("first"), "name");
});

test("buffer: letters build up, Backspace removes, Escape clears", () => {
  let b = "";
  for (const k of "woo") b = nextJumpBuffer(b, k) ?? b;
  assert.equal(b, "woo");
  assert.equal(nextJumpBuffer(b, "Backspace"), "wo");
  assert.equal(nextJumpBuffer(b, "Escape"), "");
});

test("buffer: keys that are not typing are ignored", () => {
  assert.equal(nextJumpBuffer("", "ArrowDown"), null);
  assert.equal(nextJumpBuffer("ab", "Enter"), null);
  assert.equal(nextJumpBuffer("ab", "Tab"), null);
  assert.equal(nextJumpBuffer("", "Backspace"), null);
  assert.equal(nextJumpBuffer("", "Escape"), null);
  assert.equal(nextJumpBuffer("", " "), null); // leading space
  assert.equal(nextJumpBuffer("john", " "), "john ");
});

test("typing only edits the buffer: it never commits", () => {
  assert.deepEqual(jumpKeyAction("", "r"), { kind: "buffer", buffer: "r" });
  assert.deepEqual(jumpKeyAction("r", "o"), { kind: "buffer", buffer: "ro" });
  assert.deepEqual(jumpKeyAction("ro", "Backspace"), { kind: "buffer", buffer: "r" });
});

test("Enter commits only while there is typed text", () => {
  assert.deepEqual(jumpKeyAction("ro", "Enter"), { kind: "commit" });
  assert.deepEqual(jumpKeyAction("", "Enter"), { kind: "none" }); // existing Enter behaviour is kept
});

test("Escape cancels only while there is typed text", () => {
  assert.deepEqual(jumpKeyAction("ro", "Escape"), { kind: "cancel" });
  assert.deepEqual(jumpKeyAction("", "Escape"), { kind: "none" });
});

test("other keys are left to the list (arrows, Tab) ", () => {
  assert.deepEqual(jumpKeyAction("ro", "ArrowDown"), { kind: "none" });
  assert.deepEqual(jumpKeyAction("", "ArrowDown"), { kind: "none" });
  assert.deepEqual(jumpKeyAction("ro", "Tab"), { kind: "none" });
  assert.deepEqual(jumpKeyAction("", "Backspace"), { kind: "none" });
});
