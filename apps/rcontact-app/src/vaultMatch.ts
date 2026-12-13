import type { VaultFile } from "./types";

/**
 * Comparison key for a vault file path. The same file can be spelled several ways
 * on Windows (with the verbatim prefix, C:\x, c:/x), so strip the prefix, use
 * one separator, drop trailing separators and ignore case for Windows-style paths.
 */
export function pathKey(path: string): string {
  let s = path.replace(/^\\\\\?\\UNC\\/i, "\\\\").replace(/^\\\\\?\\/, "");
  s = s.replace(/\\/g, "/");
  while (s.length > 1 && s.endsWith("/")) s = s.slice(0, -1);
  if (/^[a-z]:/i.test(s) || s.startsWith("//")) s = s.toLowerCase();
  return s;
}

/** The entry of the vault list that is the vault v (matched by id, then by path). */
export function findVaultFile(files: VaultFile[], v: { path: string; vault_id: string }): VaultFile | undefined {
  return files.find((f) => !!f.vault_id && f.vault_id === v.vault_id) ?? files.find((f) => pathKey(f.path) === pathKey(v.path));
}

/** The entry of the vault list for a bare path (matched by normalized path). */
export function findVaultFileByPath(files: VaultFile[], path: string): VaultFile | undefined {
  return files.find((f) => f.path === path) ?? files.find((f) => pathKey(f.path) === pathKey(path));
}
