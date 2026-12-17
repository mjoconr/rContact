// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  ADDRESS_LOOKUP_KEY,
  applySuggestion,
  buildLookupQuery,
  loadAddressLookupEnabled,
  saveAddressLookupEnabled,
  suggestionPreview,
} from "./addressLookup.ts";
import type { Address, AddressSuggestion } from "./types";

function memStore() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), raw: m };
}

const addr = (p: Partial<Address> = {}): Address => ({ label: "Main", street: "", city: "", state: "", zip: "", country: "", ...p });
const sug = (p: Partial<AddressSuggestion> = {}): AddressSuggestion => ({
  display_name: "",
  street: "",
  city: "",
  state: "",
  zip: "",
  country: "",
  ...p,
});

test("query joins the filled fields cleanly", () => {
  assert.equal(
    buildLookupQuery(addr({ street: " 1 King William St ", city: "Adelaide", state: "SA", zip: "5000", country: "Australia" })),
    "1 King William St, Adelaide, SA 5000, Australia",
  );
  assert.equal(buildLookupQuery(addr({ city: "Burra", country: "Australia" })), "Burra, Australia");
  assert.equal(buildLookupQuery(addr({ zip: "5000" })), "5000");
  assert.equal(buildLookupQuery(addr({ street: "12  High\nStreet" })), "12 High Street");
});

test("a new contact starts with an empty query", () => {
  assert.equal(buildLookupQuery(addr()), "");
  assert.equal(buildLookupQuery(addr({ street: "   " })), "");
});

test("applying a suggestion fills every field it has and keeps the label", () => {
  const before = addr({ label: "Office", street: "1 King Wiliam St", city: "Adelade", state: "", zip: "", country: "" });
  const after = applySuggestion(
    before,
    sug({ street: "1 King William Street", city: "Adelaide", state: "SA", zip: "5000", country: "Australia" }),
  );
  assert.deepEqual(after, {
    label: "Office",
    street: "1 King William Street",
    city: "Adelaide",
    state: "SA",
    zip: "5000",
    country: "Australia",
  });
  assert.equal(before.city, "Adelade", "the original is not changed");
});

test("fields the suggestion lacks are left as they were", () => {
  const after = applySuggestion(addr({ street: "Lot 5 Main Rd", zip: "5417" }), sug({ city: "Burra", state: "SA", country: "Australia" }));
  assert.equal(after.street, "Lot 5 Main Rd");
  assert.equal(after.zip, "5417");
  assert.equal(after.city, "Burra");
});

test("suggestion preview reads like an address line", () => {
  assert.equal(
    suggestionPreview(sug({ street: "Unter den Linden 1", city: "Berlin", zip: "10117", country: "Germany" })),
    "Unter den Linden 1, Berlin, 10117, Germany",
  );
});

test("address lookup setting defaults to on and is remembered", () => {
  const s = memStore();
  assert.equal(loadAddressLookupEnabled(s), true);
  saveAddressLookupEnabled(false, s);
  assert.equal(s.raw.get(ADDRESS_LOOKUP_KEY), "off");
  assert.equal(loadAddressLookupEnabled(s), false);
  saveAddressLookupEnabled(true, s);
  assert.equal(loadAddressLookupEnabled(s), true);
  assert.equal(loadAddressLookupEnabled(null), true, "no storage: on");
});
