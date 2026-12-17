// Run with: npm test
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { Field, PasswordInput } from "./components/Field.tsx";
import { fieldSpelling } from "./spelling.ts";

/** Attributes of the first <input> or <textarea> in the rendered markup. */
function attrs(html: string): { spellcheck?: string; autocorrect?: string; tag: string } {
  const m = html.match(/<(input|textarea)\b([^>]*)>/);
  assert.ok(m, "no input rendered: " + html);
  const a = m[2];
  const get = (name: string) => a.match(new RegExp(" " + name + '="([^"]*)"', "i"))?.[1];
  return { tag: m[1], spellcheck: get("spellcheck"), autocorrect: get("autocorrect") };
}
const render = (el: React.ReactElement) => attrs(renderToStaticMarkup(el));

test("notes (multiline Field) have spell checking and autocorrect on", () => {
  const a = render(<Field label="Note 1" value="" multiline />);
  assert.equal(a.tag, "textarea");
  assert.equal(a.spellcheck, "true");
  assert.equal(a.autocorrect, "on");
});

test("a multiline Field can still turn spell checking off", () => {
  const a = render(<Field label="Code" value="" multiline spellCheck={false} />);
  assert.equal(a.spellcheck, "false");
  assert.equal(a.autocorrect, "off");
  const b = render(<Field label="Code" value="" multiline spellCheck={false} autoCorrect="on" />);
  assert.equal(b.autocorrect, "on");
});

test("a single-line text Field stays unchecked unless asked (names, emails, phones, codes)", () => {
  const a = render(<Field label="Last" value="Example" />);
  assert.equal(a.tag, "input");
  assert.equal(a.spellcheck, "false");
  assert.equal(a.autocorrect, "off");
});

test("a prose single-line Field turns both on", () => {
  const a = render(<Field label="Company" value="" spellCheck autoCorrect="on" />);
  assert.equal(a.spellcheck, "true");
  assert.equal(a.autocorrect, "on");
  // Asking for spell checking alone also turns autocorrect on.
  assert.equal(render(<Field label="Company" value="" spellCheck />).autocorrect, "on");
});

test("password Fields are never spell-checked or autocorrected", () => {
  const a = render(<Field label="Master password" type="password" value="" />);
  assert.equal(a.spellcheck, "false");
  assert.equal(a.autocorrect, "off");
  const b = render(<Field label="Sync token" type="password" noReveal value="" />);
  assert.equal(b.spellcheck, "false");
  assert.equal(b.autocorrect, "off");
  const c = render(<PasswordInput value="" />);
  assert.equal(c.spellcheck, "false");
  assert.equal(c.autocorrect, "off");
});

test("fieldSpelling rules", () => {
  assert.deepEqual(fieldSpelling({ multiline: true }), { spellCheck: true, autoCorrect: "on" });
  assert.deepEqual(fieldSpelling({}), { spellCheck: false, autoCorrect: "off" });
  assert.deepEqual(fieldSpelling({ spellCheck: true }), { spellCheck: true, autoCorrect: "on" });
  assert.deepEqual(fieldSpelling({ spellCheck: true, autoCorrect: "off" }), { spellCheck: true, autoCorrect: "off" });
  assert.deepEqual(fieldSpelling({ multiline: true, spellCheck: false }), { spellCheck: false, autoCorrect: "off" });
});
