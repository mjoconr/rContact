import type { LinkNotice, LinkedVaultView } from "./types";

export type SharedLinkStatus = "unlocked" | "needs_reunlock" | "missing";

/** Exactly one status for a linked shared vault card. */
export function linkedVaultStatus(lv: LinkedVaultView, notice?: LinkNotice | null): SharedLinkStatus {
  if (notice?.problem === "missing_file") return "missing";
  if (notice?.problem === "unlock_failed" || !lv.unlocked) return "needs_reunlock";
  return "unlocked";
}

export function linkedVaultStatusLabel(status: SharedLinkStatus): string {
  if (status === "missing") return "Missing on this device";
  if (status === "needs_reunlock") return "Needs re-unlock";
  return "Unlocked";
}

export function roleLabel(role: string | undefined): "Owner" | "Member" {
  return role === "member" ? "Member" : "Owner";
}

export function tokenServerLabel(opts: {
  unlocked: boolean;
  has_sync?: boolean;
  has_token?: boolean;
  server_url?: string;
  sync_role?: string;
}): string {
  if (!opts.unlocked) return "Token: — · unlock to see the server";
  if (!opts.has_sync && !opts.has_token) return "Token: none · no sync server";
  const role = roleLabel(opts.sync_role);
  const server = (opts.server_url ?? "").replace(/^https?:\/\//, "") || "sync server";
  return `Token: ${role} · ${server}`;
}
