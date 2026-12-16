import { findVaultFileByPath } from "./vaultMatch.ts";
import type { VaultFile } from "./types";

/**
 * The last opened vault now lives in the app's vault list file (Rust side). rContact 1.0.5
 * kept it in localStorage (vault id and path only, never a password or key); that value is
 * handed over once, then removed.
 */
const KEY = "rcontact.lastVault";

export interface LastVault {
  vault_id: string | null;
  path: string;
}

type Store = Pick<Storage, "getItem" | "removeItem">;

function store(): Store | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** The value rContact 1.0.5 remembered, if any. */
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

export function clearLastVault(s: Store | null = store()): void {
  try {
    s?.removeItem(KEY);
  } catch {
    // Storage unavailable: nothing to clear.
  }
}

/**
 * Hand the 1.0.5 value to the vault list once (`adopt` is the backend call), then forget it.
 * Returns the vault the backend now selects first, or undefined when there was nothing to
 * hand over or the call failed (it is tried again next time).
 */
export async function migrateLastVault(
  adopt: (path: string, vaultId: string | null) => Promise<string | null>,
  s: Store | null = store(),
): Promise<string | null | undefined> {
  const last = loadLastVault(s);
  if (!last) return undefined;
  try {
    const first = await adopt(last.path, last.vault_id);
    clearLastVault(s);
    return first;
  } catch {
    return undefined;
  }
}

/**
 * Which vault the lock screen selects: the one asked for (after a lock or a switch), else the
 * last opened one from the vault list, else the first in the list. `files` holds only the
 * vaults shown in the list, so a removed or deleted vault is never picked.
 */
export function pickInitialVault(files: VaultFile[], preselect: string | null, lastPath: string | null): string {
  const wanted = preselect ? findVaultFileByPath(files, preselect) : undefined;
  const last = lastPath ? findVaultFileByPath(files, lastPath) : undefined;
  return wanted?.path ?? last?.path ?? files[0]?.path ?? "";
}
