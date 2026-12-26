// Mirrors the serde types in crates/rcontact-core (snake_case JSON).

export interface LabeledValue {
  label: string;
  value: string;
  /** Phone extension (optional; omitted when empty). */
  ext?: string;
}

export interface Address {
  label: string;
  street: string;
  city: string;
  state: string;
  zip: string;
  country: string;
}

/** One address lookup result, already split into the address fields. */
export interface AddressSuggestion {
  display_name: string;
  street: string;
  city: string;
  state: string;
  zip: string;
  country: string;
}

export interface CallLogEntry {
  contact_by: string;
  scheduled: string;
  completed: string;
  contact_type: string;
  duration: string;
  flags: number;
  notes: string;
}

export interface CredentialEntry {
  id: string;
  label: string;
  url: string;
  username: string;
  password: string;
  notes: string;
  created_at: number;
  updated_at: number;
  source: string;
  /** Base32 secret or otpauth:// URI; empty/absent = 2FA codes off. */
  totp_secret?: string;
  /** Previous passwords, oldest first. */
  password_history?: PasswordHistoryEntry[];
}

export interface PasswordHistoryEntry {
  password: string;
  changed_at: number;
}

/**
 * What the backend sends instead of a stored login password (and each previous password).
 * The real value only comes through `revealLoginPassword` / `copyLoginPassword` after Face ID /
 * Touch ID / PIN / master-password confirmation. Saving a contact that still holds the mask keeps
 * the stored password. Must match `rcontact_core::redact::PASSWORD_MASK`.
 */
export const PASSWORD_MASK = "\u2063rcontact:hidden-password\u2063";

/** True when `password` is the stand-in for a stored (hidden) password. */
export function isMaskedPassword(password: string | null | undefined): boolean {
  return password === PASSWORD_MASK;
}

export interface SharedRecordLink {
  target_vault_id: string;
  target_vault_name: string;
  target_record_id: string;
  shared_at: number;
  include_notes: boolean;
  include_logins: boolean;
}

export interface Contact {
  id: string;
  legacy_id: number | null;
  row_num: number | null;
  created: string;
  created_by: string;
  modified: string;
  modified_by: string;
  salutation: string;
  prefix: string;
  first_name: string;
  middle_name: string;
  last_name: string;
  suffix: string;
  title: string;
  company: string;
  department: string;
  address: Address;
  phone: string;
  phone_ext: string;
  phone_type: string;
  fax: string;
  email: string;
  email_type: string;
  email_flags: number;
  flags: number;
  custom: string[];
  note1: string;
  note2: string;
  categories: string[];
  phones: LabeledValue[];
  emails: LabeledValue[];
  addresses: Address[];
  dates: LabeledValue[];
  websites: LabeledValue[];
  extra_fields: LabeledValue[];
  call_log: CallLogEntry[];
  credentials: CredentialEntry[];
  conflict_of: string | null;
  shared_links?: SharedRecordLink[];
  /** When the contact was moved to Recently Deleted (ms since epoch); absent/null = active. */
  deleted_at?: number | null;
  /** Vault this contact lives in (set by the backend; not stored in the record). */
  vault_id?: string;
  updated_at: number;
  device_id: string;
}

export interface ContactSummary {
  id: string;
  row_num: number | null;
  company: string;
  last_name: string;
  first_name: string;
  display_name: string;
  letter: string;
  phone: string;
  has_logins: boolean;
  login_count: number;
  flagged_notes: boolean;
  is_conflict_copy: boolean;
  shared_count: number;
  /** Set when the contact is in Recently Deleted (ms since epoch). */
  deleted_at: number | null;
  snippet: string | null;
  /** Vault this contact lives in. */
  vault_id?: string;
  /** Display name of a linked vault; empty for contacts in the open vault. */
  vault_name?: string;
  /** True when the contact lives in a linked vault. */
  linked?: boolean;
}

/** Stable UI key so two vaults can never collide on contact id. */
export function contactKey(c: { id: string; vault_id?: string | null }): string {
  return c.vault_id ? `${c.vault_id}:${c.id}` : c.id;
}

export function parseContactKey(key: string): { vaultId: string | null; id: string } {
  const i = key.indexOf(":");
  if (i < 0) return { vaultId: null, id: key };
  return { vaultId: key.slice(0, i), id: key.slice(i + 1) };
}

export type Confidence = "low" | "medium" | "high";

export interface CredentialSuggestion {
  source_field: string;
  label: string;
  url: string;
  username: string;
  password: string;
  is_pin: boolean;
  confidence: Confidence;
  lines: number[];
  /** Exact byte range of the password inside the note; only that value is replaced when moved. */
  value_start?: number | null;
  value_end?: number | null;
}

export interface NoteScan {
  flagged: boolean;
  suggestions: CredentialSuggestion[];
  /** Passwords already saved as Logins that are still sitting in the notes. */
  already_moved?: number;
}

export interface VaultFile {
  path: string;
  file_name: string;
  /** Display name: the vault's own name (saved when it was last unlocked here) or a name set on this device. */
  label: string;
  /** Id of the vault in this file (null if it could not be read). */
  vault_id?: string | null;
  /** Unix ms of the last unlock on this device. */
  last_opened?: number | null;
  /** Lives outside the app's vault folder (added with "Open Existing Vault…"). */
  external?: boolean;
  /** Removed from the list (the file is kept and can be shown again). */
  hidden?: boolean;
  /** Member-role shared vaults hide the file path. */
  hide_path?: boolean;
}

/** The vault list for the switcher and Manage Vaults. */
export interface KnownVaults {
  /** Every vault, including ones removed from the list (hidden). */
  vaults: VaultFile[];
  /** The vault to select first: the open one, else the last opened one. */
  last_path: string | null;
  /** The vault open right now, if any. */
  open_path: string | null;
  /** Where new vaults are created. */
  folder: string;
}

export interface VaultInfo {
  path: string;
  vault_id: string;
  name: string;
  custom_labels: string[];
  contact_count: number;
  /** Contacts in Recently Deleted. */
  trash_count: number;
  has_sync: boolean;
  /** Server records the last completed sync had to reject (0 = clean). */
  sync_rejected: number;
  /** Stored records this device could not load; kept untouched, shown as a warning. */
  quarantined: QuarantinedRecord[];
  /** Linked shared vaults shown inline in this vault's contact list. */
  linked_vaults?: LinkedVaultView[];
  /** Linked vaults that could not be opened on this device. */
  link_notices?: LinkNotice[];
  /** `owner` or `member` for this vault's sync token. Missing means owner. */
  sync_role?: "owner" | "member" | string;
  /** Member vaults hide the file path. */
  hide_path?: boolean;
}

export interface LinkedVaultView {
  vault_id: string;
  name: string;
  unlocked: boolean;
  sync_role?: "owner" | "member" | string;
  /** True when the linked vault has its own sync server and token. */
  has_sync?: boolean;
  /** Sync server address of the linked vault, when it is unlocked and synced. */
  server_url?: string;
  has_token?: boolean;
  /** Active contacts in the linked vault, when it is unlocked. */
  contact_count?: number;
}

export interface LinkNotice {
  target_vault_id: string;
  display_name: string;
  problem: "missing_file" | "unlock_failed";
  message: string;
}

export interface LinkTarget {
  vault_id: string;
  path: string;
  label: string;
}

/** A stored record this device could not load (damaged, or a record type from a newer rContact). */
export interface QuarantinedRecord {
  id: string;
  kind_hint: string | null;
  /** Human-readable explanation (never contains decrypted data). */
  reason: string;
  /** True when the stored data failed to decrypt (damaged on this device). */
  unreadable: boolean;
}

export interface ImportStats {
  signature: string;
  version: string;
  contacts: number;
  categories: number;
  phones: number;
  emails: number;
  addresses: number;
  dates: number;
  websites: number;
  extra_fields: number;
  call_log_entries: number;
  orphaned_rows: number;
  flagged_notes: number;
  suggested_logins: number;
}

export interface ImportOutcome {
  stats: ImportStats;
  vault: VaultInfo;
}

export interface SyncConfigView {
  server_url: string;
  has_token: boolean;
}

/** What the "Pair iPhone / iPad" dialog shows (the token itself never reaches the UI). */
export interface PairingView {
  /** `data:image/svg+xml;base64,…` QR code. */
  qr: string;
  vault_name: string;
  server_url: string;
}

/** What a scanned / pasted setup code says (without its token). */
export interface PairingPreview {
  server_url: string;
  vault_id: string;
  vault_name: string;
}

/** Result of "Use an Invite Code" (the token is never sent back to the UI). */
export interface InviteOutcome {
  invite: { server_url: string; vault_id: string; label: string | null };
  /** The vault as it is now (new vault id, sync on). */
  vault: VaultInfo;
  /** First sync; null when it failed (see sync_error). */
  report: SyncReport | null;
  sync_error: string | null;
}

export interface SyncReport {
  pulled: number;
  pushed: number;
  /** Records that actually changed locally (excludes our own pushes echoed back). */
  applied: number;
  merged: number;
  conflicts: number;
  conflict_copies: number;
  /** Server records that failed verification / decryption and were NOT applied.
   *  Never 0-by-omission: the UI must warn whenever this is above 0. */
  rejected: number;
  retries: number;
  latest_seq: number;
}

export function emptyAddress(label = ""): Address {
  return { label, street: "", city: "", state: "", zip: "", country: "" };
}

export function newContact(): Contact {
  return {
    id: "",
    legacy_id: null,
    row_num: null,
    created: "",
    created_by: "",
    modified: "",
    modified_by: "",
    salutation: "",
    prefix: "",
    first_name: "",
    middle_name: "",
    last_name: "",
    suffix: "",
    title: "",
    company: "",
    department: "",
    address: emptyAddress("Main"),
    phone: "",
    phone_ext: "",
    phone_type: "Office",
    fax: "",
    email: "",
    email_type: "Internet",
    email_flags: 0,
    flags: 0,
    custom: ["", "", "", ""],
    note1: "",
    note2: "",
    categories: [],
    phones: [],
    emails: [],
    addresses: [],
    dates: [],
    websites: [],
    extra_fields: [],
    call_log: [],
    credentials: [],
    conflict_of: null,
    updated_at: 0,
    device_id: "",
  };
}

export function newCredential(partial: Partial<CredentialEntry> = {}): CredentialEntry {
  const now = Date.now();
  return {
    id: crypto.randomUUID ? crypto.randomUUID() : `${now}-${Math.random()}`,
    label: "",
    url: "",
    username: "",
    password: "",
    notes: "",
    created_at: now,
    updated_at: now,
    source: "",
    ...partial,
  };
}

/** "daily": lock when the app restarts or a new local calendar day starts; "idle": after `auto_lock_minutes`. */
export type LockMode = "daily" | "idle";

/** Per-vault lock settings on this device (Settings → Security). */
export interface LockSettings {
  lock_mode: LockMode;
  /** Idle minutes (1–240), used when `lock_mode` is "idle". */
  auto_lock_minutes: number;
  /** Minutes saved passwords stay available after the master password (1–240), on devices without Face ID / Touch ID / PIN. */
  secret_unlock_minutes: number;
}

export const DEFAULT_LOCK_SETTINGS: LockSettings = { lock_mode: "daily", auto_lock_minutes: 10, secret_unlock_minutes: 30 };

/** How Show / Copy of saved login passwords is confirmed on this device. */
export interface SecretAuthStatus {
  mode: "biometric" | "pin" | "password";
  fast_unlock_available: boolean;
  /** Seconds left in the master-password window (password mode). */
  unlocked_remaining_secs: number | null;
  secret_unlock_minutes: number;
  /** "Face ID", "Touch ID", "Apple Watch" or "Passcode" in biometric mode. */
  label: string | null;
}

/** Result of an update check (desktop builds only do real checks). */
export interface UpdateProgress {
  phase: "downloading" | "installing";
  downloaded: number;
  total?: number | null;
}

export interface UpdateStatus {
  available: boolean;
  /** The updater signing key is set up in this build. */
  configured: boolean;
  version?: string | null;
  notes?: string | null;
  current_version: string;
  message?: string | null;
}

export type PasswordMode = "random" | "passphrase";

export interface PasswordOptions {
  mode: PasswordMode;
  length: number;
  uppercase: boolean;
  lowercase: boolean;
  numbers: boolean;
  symbols: boolean;
  avoid_ambiguous: boolean;
  custom_symbols: string | null;
  word_count: number;
  separator: string;
  include_number: boolean;
  capitalize: boolean;
}

export const DEFAULT_PASSWORD_OPTIONS: PasswordOptions = {
  mode: "random",
  length: 16,
  uppercase: true,
  lowercase: true,
  numbers: true,
  symbols: true,
  avoid_ambiguous: true,
  custom_symbols: null,
  word_count: 4,
  separator: "-",
  include_number: true,
  capitalize: true,
};

export interface TotpCode {
  code: string;
  seconds_remaining: number;
  period: number;
}

/** Result of moving/copying a contact to another vault. */
export interface TransferResult {
  /** The source contact (with updated share links) when a copy was kept; null after a move. */
  source: Contact | null;
  target_vault_name: string;
  /** false = a copy was kept in this vault. */
  moved: boolean;
  source_removed: boolean;
}

export interface ShareTarget {
  vault_id: string;
  path: string;
  label: string;
  needs_password: boolean;
}

export interface QuickUnlockStatus {
  supported: boolean;
  /** Device unlock (system keychain; Face ID / passcode on iPhone) is on. */
  enabled: boolean;
  /** An app PIN is set for this vault on this device. */
  pin_enabled: boolean;
  /** Name of the device prompt ("Face ID", "Touch ID", "Apple Watch", "Mac Password", "Passcode"); null on Windows / Linux. */
  biometric: string | null;
}

/** Kind of build (from the Rust `platform_info` command). */
/** Native voice search (iPhone, Apple Speech). */
export interface VoiceAvailability {
  available: boolean;
  reason?: string;
}

/** Streamed while voice search listens. */
export type VoiceEvent =
  | { type: "result"; text: string; isFinal: boolean }
  | { type: "state"; listening: boolean; error?: string; errorCode?: string };

export interface PlatformInfo {
  kind: "desktop" | "mobile";
  os: string;
  mobile: boolean;
}

/** Days a contact stays restorable in Recently Deleted before it is permanently removed. */
export const TRASH_RETENTION_DAYS = 30;
const DAY_MS = 24 * 60 * 60 * 1000;

/** "Deleted today" / "Deleted 3d ago" plus "27 days left", for the Recently Deleted list. */
export function trashAge(deletedAt: number | null | undefined, now = Date.now()): { ago: string; left: string } {
  const at = deletedAt ?? now;
  const days = Math.max(0, Math.floor((now - at) / DAY_MS));
  const leftDays = Math.max(0, Math.ceil((at + TRASH_RETENTION_DAYS * DAY_MS - now) / DAY_MS));
  return {
    ago: days === 0 ? "Deleted today" : `Deleted ${days}d ago`,
    left: leftDays === 0 ? "removed soon" : leftDays === 1 ? "1 day left" : `${leftDays} days left`,
  };
}

export interface CreatorConfigView {
  server_url: string;
  has_token: boolean;
}

export interface TokenMeta {
  id: string;
  label: string;
  role: string;
  created_at: number;
  last_used_at: number | null;
  revoked_at: number | null;
}

export interface InviteMeta {
  id: string;
  label: string;
  created_at: number;
  expires_at: number;
  redeemed_at: number | null;
  revoked_at: number | null;
}

export interface SharingView {
  tokens: TokenMeta[];
  invites: InviteMeta[];
}

export interface MintedInviteView {
  invite_id: string;
  code: string;
  label: string;
  expires_at: number;
}

export interface AccessLostNotice {
  vault_id: string;
  reason: string;
  main: boolean;
  message: string;
}

export function isMemberVault(role: string | undefined | null): boolean {
  return role === "member";
}

export function contactLivesInMemberVault(
  vault: VaultInfo,
  contactVaultId?: string | null,
): boolean {
  if (!contactVaultId || contactVaultId === vault.vault_id) return isMemberVault(vault.sync_role);
  const linked = (vault.linked_vaults ?? []).find((v) => v.vault_id === contactVaultId);
  return isMemberVault(linked?.sync_role);
}

/** Payload of the `sync-remote-updated` event (a background / live sync changed this device). */
export interface RemoteUpdate {
  pulled: number;
  pushed: number;
  applied: number;
  conflict_copies: number;
  /** Server records this sync had to reject. */
  rejected: number;
  seq: number;
}
