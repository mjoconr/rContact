import { findVaultFileByPath, pathKey } from "./vaultMatch.ts";
import type { VaultFile } from "./types";

/**
 * Remembers which vault was opened last, so the lock / open screen selects it next time
 * (at launch and after locking). Only the vault's id and path are stored, in localStorage;
 * never a password or key.
 */
const KEY = "rcontact.lastVault";

export interface LastVault {
  vault_id: string | null;
  path: string;
}

type Store = Pick<Storage, "getItem" | "setItem">;

function store(): Store | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

export function saveLastVault(v: { path: string; vault_id?: string | null }, s: Store | null = store()): void {
  try {
    s?.setItem(KEY, JSON.stringify({ vault_id: v.vault_id || null, path: v.path } satisfies LastVault));
  } catch {
    // Storage unavailable (private mode etc.): just don't remember.
  }
}

export function loadLastVault(s: Store | null = store()): LastVault | null {
  try {
    const raw = s?.getItem(KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as Partial<LastVault> | null;
    if (!v || typeof v.path !== "string" || !v.path) return null;
    return { vault_id: typeof v.vault_id === "string" && v.vault_id ? v.vault_id : null, path: v.path };
  } catch {
    return null;
  }
}

/** The remembered vault in the current list (by id first, then by path), if it still exists. */
export function findLastVault(files: VaultFile[], last: LastVault | null): VaultFile | undefined {
  if (!last) return undefined;
  const byId = last.vault_id ? files.find((f) => !!f.vault_id && f.vault_id === last.vault_id) : undefined;
  return byId ?? files.find((f) => pathKey(f.path) === pathKey(last.path)) ?? findVaultFileByPath(files, last.path);
}

/**
 * Which vault the lock screen selects: the one asked for (after a lock or a switch), else the
 * last opened one, else the first in the list. A vault that no longer exists is skipped.
 */
export function pickInitialVault(files: VaultFile[], preselect: string | null, last: LastVault | null): string {
  const wanted = preselect ? findVaultFileByPath(files, preselect) : undefined;
  return wanted?.path ?? findLastVault(files, last)?.path ?? files[0]?.path ?? "";
}
