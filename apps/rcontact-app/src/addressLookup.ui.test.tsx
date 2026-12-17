// Run with: npm test (bundled by test-tsx.mjs)
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { AddressEditor } from "./components/Field";
import { ADDRESS_LOOKUP_KEY } from "./addressLookup";
import { emptyAddress } from "./types";

function withStorage(value: string | null, fn: () => void) {
  const m = new Map<string, string>();
  if (value !== null) m.set(ADDRESS_LOOKUP_KEY, value);
  const g = globalThis as unknown as { localStorage?: unknown };
  const prev = g.localStorage;
  g.localStorage = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
  try {
    fn();
  } finally {
    g.localStorage = prev;
  }
}

const render = () => renderToStaticMarkup(<AddressEditor address={emptyAddress("Home")} onChange={() => {}} />);

test("address cards show Look up by default", () => {
  withStorage(null, () => assert.match(render(), />Look up</));
});

test("Look up is hidden when turned off in Settings", () => {
  withStorage("off", () => assert.doesNotMatch(render(), /Look up/));
  withStorage("on", () => assert.match(render(), />Look up</));
});
