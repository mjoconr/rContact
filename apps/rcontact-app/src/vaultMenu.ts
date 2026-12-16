import { findVaultFile } from "./vaultMatch.ts";
import type { VaultFile } from "./types";

/**
 * The toolbar vault menu: the vaults (the open one selected), a separator, then
 * "＋ New Vault…", "📂 Open Existing Vault…" (computers only) and "Manage Vaults…".
 * Kept free of React so it can be unit-tested.
 */
export const NEW_VAULT = "__new__";
export const OPEN_VAULT = "__open__";
export const MANAGE_VAULTS = "__manage__";
const SEPARATOR = "__sep__";

export interface VaultMenuOption {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface VaultMenu {
  /** The value the select shows: the open vault's list entry. */
  value: string;
  options: VaultMenuOption[];
}

export function vaultMenu(
  vaults: VaultFile[],
  current: { path: string; vault_id: string; name: string },
  canOpenExisting: boolean,
): VaultMenu {
  const visible = vaults.filter((v) => !v.hidden);
  const currentFile = findVaultFile(visible, current);
  const value = currentFile?.path ?? current.path;
  const options: VaultMenuOption[] = [];
  // The open vault always shows, even before the list has loaded.
  if (!currentFile) options.push({ value, label: current.name });
  for (const v of visible) options.push({ value: v.path, label: v === currentFile ? current.name : v.label });
  options.push({ value: SEPARATOR, label: "──────────", disabled: true });
  options.push({ value: NEW_VAULT, label: "＋ New Vault…" });
  if (canOpenExisting) options.push({ value: OPEN_VAULT, label: "📂 Open Existing Vault…" });
  options.push({ value: MANAGE_VAULTS, label: "Manage Vaults…" });
  return { value, options };
}

export type VaultMenuAction =
  | { kind: "switch"; path: string }
  | { kind: "new" }
  | { kind: "open" }
  | { kind: "manage" }
  | { kind: "none" };

/** What picking `selected` in the menu does, when `current` is the open vault's entry. */
export function vaultMenuAction(selected: string, current: string): VaultMenuAction {
  if (selected === NEW_VAULT) return { kind: "new" };
  if (selected === OPEN_VAULT) return { kind: "open" };
  if (selected === MANAGE_VAULTS) return { kind: "manage" };
  if (!selected || selected === SEPARATOR || selected === current) return { kind: "none" };
  return { kind: "switch", path: selected };
}
