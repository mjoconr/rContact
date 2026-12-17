/**
 * Spell checking and autocorrect per kind of field. Spread onto an <input> / <textarea>:
 * `{...PROSE}` for notes and other plain text, `{...NO_SPELLING}` for passwords, logins,
 * URLs, email addresses, phone numbers, codes, search and names.
 *
 * The web views only act on these settings when spell checking is on underneath: macOS,
 * Windows, iPhone/iPad and Android use the system spell checker; on Linux the app turns
 * WebKitGTK's spell checking on at startup (see src-tauri/src/lib.rs).
 */
export const PROSE = { spellCheck: true, autoCorrect: "on" } as const;
export const NO_SPELLING = { spellCheck: false, autoCorrect: "off", autoCapitalize: "off" } as const;

export interface SpellingProps {
  spellCheck?: boolean;
  autoCorrect?: string;
}

/**
 * What a `<Field>` ends up with. Notes (multiline) are prose unless told otherwise; a
 * single-line text field and every password field stay unchecked unless asked.
 */
export function fieldSpelling(
  props: SpellingProps & { multiline?: boolean; type?: string },
): { spellCheck: boolean; autoCorrect: string } {
  const prose = !!props.multiline && props.type !== "password";
  const spellCheck = props.spellCheck ?? prose;
  const autoCorrect = props.autoCorrect ?? (spellCheck ? "on" : "off");
  return { spellCheck, autoCorrect };
}
