// Backend bridge: real Tauri commands when running inside the app,
// an in-memory mock (synthetic data only) when opened in a plain browser.

import type {
  AddressSuggestion,
  Contact,
  ContactSummary,
  CredentialSuggestion,
  ImportOutcome,
  KnownVaults,
  NoteScan,
  SyncConfigView,
  PairingPreview,
  PairingView,
  PasswordOptions,
  PlatformInfo,
  QuickUnlockStatus,
  LockSettings,
  SecretAuthStatus,
  ShareTarget,
  SyncReport,
  InviteOutcome,
  LinkTarget,
  TransferResult,
  TotpCode,
  RemoteUpdate,
  UpdateProgress,
  UpdateStatus,
  VaultFile,
  VoiceAvailability,
  VoiceEvent,
  VaultInfo,
  CreatorConfigView,
  SharingView,
  MintedInviteView,
  AccessLostNotice,
} from "./types";
import { createMockBackend } from "./mock";

export interface Backend {
  readonly isMock: boolean;
  /** The vault list (without vaults removed from it), sorted by name. */
  listVaults(): Promise<VaultFile[]>;
  /** Every vault, including removed ones, plus which one to select first. */
  knownVaults(): Promise<KnownVaults>;
  /** One-time hand-over of the last-opened vault remembered by rContact 1.0.5. Returns the vault to select first. */
  adoptLegacyLastVault(path: string, vaultId: string | null): Promise<string | null>;
  /** Show a file picker for a .vault file (null when cancelled). */
  pickVaultFile(): Promise<string | null>;
  /** Computer: add a .vault file from anywhere on disk. iPhone/iPad: copy a backup into the app. */
  addExistingVault(path: string): Promise<VaultFile>;
  /** Copy an encrypted .vault backup into this device's vault list. */
  importVaultBackup(path: string): Promise<VaultFile>;
  /** Rename a vault: the open one for real (syncs), any other only on this device. Returns the open vault's new info. */
  renameKnownVault(path: string, label: string): Promise<VaultInfo | null>;
  /** Remove a vault from the list. The file is never deleted. */
  forgetVault(path: string): Promise<void>;
  /** Show a removed vault again. */
  restoreVault(path: string): Promise<void>;
  createVault(name: string, password: string): Promise<VaultInfo>;
  openVault(path: string, password: string): Promise<VaultInfo>;
  lockVault(): Promise<void>;
  /** Heartbeat for the Rust-side auto-lock (call on user activity, throttled). */
  touchActivity(): Promise<void>;
  /**
   * Called when the backend locked the vault by itself: `"idle"` (idle timeout) or `"new-day"`
   * (daily lock backstop). Returns an unsubscribe function.
   */
  onBackendLocked(cb: (reason: string) => void): Promise<() => void>;
  /** Live sync (or a background sync) changed this device's data; refresh what's on screen. */
  onRemoteUpdated(cb: (u: RemoteUpdate) => void): Promise<() => void>;
  /** A shared vault was revoked or wiped; the local copy was deleted. */
  onAccessLost(cb: (n: AccessLostNotice) => void): Promise<() => void>;
  vaultInfo(): Promise<VaultInfo | null>;
  /** Step 2 of "Delete Vault from This Device": check the master password. Changes nothing. */
  verifyVaultPassword(password: string): Promise<void>;
  /**
   * Permanently delete the open vault from this device only (plus its Face ID /
   * Touch ID / PIN unlock). Re-checks the master password. The sync server is not contacted.
   */
  deleteVault(password: string): Promise<void>;
  listContacts(query: string, letter: string | null): Promise<ContactSummary[]>;
  getContact(id: string, vaultId?: string | null): Promise<Contact>;
  saveContact(contact: Contact): Promise<Contact>;
  /** Delete button: move to Recently Deleted (restorable for 30 days). */
  trashContact(id: string, vaultId?: string | null): Promise<void>;
  restoreContact(id: string, vaultId?: string | null): Promise<Contact>;
  /** Contacts in Recently Deleted, most recently deleted first. */
  listTrashed(): Promise<ContactSummary[]>;
  /** Permanently delete one contact that is in Recently Deleted. */
  purgeContact(id: string, vaultId?: string | null): Promise<void>;
  /** Permanently delete everything in Recently Deleted; returns how many. */
  emptyTrash(): Promise<number>;
  scanNotes(id: string, vaultId?: string | null): Promise<NoteScan>;
  extractCredential(id: string, suggestion: CredentialSuggestion, vaultId?: string | null): Promise<Contact>;
  /** Replace passwords already saved as Logins that still sit in the notes with "[moved to Login: …]". */
  cleanMovedSecrets(id: string, vaultId?: string | null): Promise<Contact>;
  generatePassword(length: number, symbols: boolean): Promise<string>;
  /** Copies text and clears the clipboard after `clearAfterSecs` if unchanged. */
  copySecret(text: string, clearAfterSecs: number): Promise<void>;
  /** Lock settings of the open vault on this device. */
  getLockSettings(): Promise<LockSettings>;
  /** Save the lock settings (minutes are clamped to 1–240); returns what was stored. */
  setLockSettings(settings: LockSettings): Promise<LockSettings>;
  /** How Show / Copy of saved passwords is confirmed here (Face ID / Touch ID, PIN or master password). */
  getSecretAuthStatus(): Promise<SecretAuthStatus>;
  /** Face ID / Touch ID prompt (no password / pin), or check the PIN / master password, for login `loginId`. */
  authorizeSecretAccess(loginId: string, action: "show" | "copy", password?: string, pin?: string): Promise<SecretAuthStatus>;
  /**
   * A stored login password (or previous password, `historyIndex` oldest first).
   * Fails with "SECRET_AUTH_REQUIRED" until access is confirmed — use `withSecretAuth`.
   */
  revealLoginPassword(contactId: string, loginId: string, historyIndex: number | null, vaultId?: string | null): Promise<string>;
  /** Copy a stored login password on the Rust side (auto-cleared). Same gate as `revealLoginPassword`. */
  copyLoginPassword(contactId: string, loginId: string, historyIndex: number | null, clearAfterSecs: number, vaultId?: string | null): Promise<void>;
  /** Open a Login's website in the default browser (http/https only). */
  openUrl(url: string): Promise<void>;
  /** Password or passphrase using the "⚙ Options" rules. */
  generatePasswordWith(options: PasswordOptions): Promise<string>;
  /** Current RFC 6238 code for a Base32 secret or otpauth:// URI. */
  totpCode(secret: string): Promise<TotpCode>;
  /** Other vaults the open contact can be shared into. */
  shareTargets(): Promise<ShareTarget[]>;
  /** Share / update the shared copy; returns the updated source contact. */
  /**
   * Move (default, `keepCopy = false`) or copy (`keepCopy = true`) a contact
   * into another vault. A move writes the target first and only then removes
   * the source (as a sync tombstone).
   */
  shareContact(
    id: string,
    targetPath: string,
    targetPassword: string | null,
    includeNotes: boolean,
    includeLogins: boolean,
    keepCopy: boolean,
    vaultId?: string | null,
  ): Promise<TransferResult>;
  /** Other vaults on this device that can be linked into the open vault. */
  linkTargets(): Promise<LinkTarget[]>;
  /** Verify the other vault's master password and link it. */
  linkVault(path: string, password: string): Promise<VaultInfo>;
  /** Stop showing a linked vault inline. Neither vault is deleted. */
  unlinkVault(vaultId: string): Promise<VaultInfo>;
  /** Re-enter a linked vault's master password after auto-unlock failed. */
  relinkVault(vaultId: string, password: string): Promise<VaultInfo>;
  /** Ask where to save, then write an encrypted backup. Returns the path or null if cancelled. */
  exportBackup(suggestedName: string): Promise<string | null>;
  /** Pick a .vault backup and copy it into the vault list. Returns the new vault or null if cancelled. */
  restoreBackup(): Promise<VaultFile | null>;
  /** Quick Unlock status of a vault file, or of the open vault when `path` is null. */
  quickUnlockStatus(path: string | null): Promise<QuickUnlockStatus>;
  setQuickUnlock(enabled: boolean, password: string | null): Promise<void>;
  quickUnlockVault(path: string): Promise<VaultInfo>;
  /** Set (pin given, needs the master password) or remove (pin null) the app PIN of the open vault. */
  setUnlockPin(password: string | null, pin: string | null): Promise<void>;
  pinUnlockVault(path: string, pin: string): Promise<VaultInfo>;
  /** Version of the running app. */
  /** Desktop or mobile build (iPhone/Android hide METZ import and auto-update). */
  platformInfo(): Promise<PlatformInfo>;
  /** Look up an address (OpenStreetMap). Only called when the user presses Search; sends only the query. */
  lookupAddress(query: string, language?: string): Promise<AddressSuggestion[]>;
  appVersion(): Promise<string>;
  /** Ask GitHub Releases whether a newer version exists (never installs). */
  checkForUpdate(): Promise<UpdateStatus>;
  /** Download, install and relaunch into the update. Desktop only. */
  installUpdate(): Promise<void>;
  /** Listen for download / install progress while `installUpdate` runs. */
  onUpdateProgress(cb: (p: UpdateProgress) => void): Promise<() => void>;
  importMdb(sourcePath: string, name: string, password: string): Promise<ImportOutcome>;
  pickImportSource(): Promise<string | null>;
  getSyncConfig(): Promise<SyncConfigView | null>;
  setSyncConfig(serverUrl: string, token: string): Promise<void>;
  syncNow(): Promise<SyncReport>;
  joinVault(serverUrl: string, token: string, vaultId: string, password: string, name: string): Promise<VaultInfo>;
  changePassword(oldPassword: string, newPassword: string): Promise<void>;
  /** QR code + summary for pairing another device (needs sync set up). */
  pairingInfo(): Promise<PairingView>;
  /** Copy the setup code (it contains the sync token) with the usual clipboard auto-clear. */
  copyPairingCode(): Promise<void>;
  /** Validate a scanned / pasted setup code and say what it points to. */
  previewPairingCode(code: string): Promise<PairingPreview>;
  /** New device: download the encrypted vault named by the code and unlock it with the master password. */
  joinVaultFromCode(code: string, password: string, name: string): Promise<VaultInfo>;
  /** Existing vault: adopt the sync server + token from a code for this same vault. */
  applyPairingCode(code: string): Promise<void>;
  /** One-step setup from a `rvault-invite:v1:…` code: adopt the invite's vault id + server + token, then sync everything up. */
  applySyncInvite(inviteCode: string, password: string): Promise<InviteOutcome>;
  getCreatorConfig(): Promise<CreatorConfigView>;
  setCreatorConfig(serverUrl: string, token: string): Promise<CreatorConfigView>;
  clearCreatorToken(): Promise<CreatorConfigView>;
  createSharedVault(name: string, password: string, label?: string): Promise<VaultInfo>;
  joinSharedVault(
    serverUrl: string,
    joinCode: string,
    password: string,
    name: string,
    linkIntoOpen: boolean,
  ): Promise<VaultInfo>;
  listSharing(vaultId?: string | null): Promise<SharingView>;
  mintMemberInvite(label?: string, vaultId?: string | null): Promise<MintedInviteView>;
  revokeMemberInvite(inviteId: string, vaultId?: string | null): Promise<SharingView>;
  revokeMemberToken(tokenId: string, vaultId?: string | null): Promise<SharingView>;
  wipeSharedVault(vaultId?: string | null): Promise<void>;
  /** Ask where to save, then write a JSON / CSV / vCard export. Returns the path or null if cancelled. */
  exportContacts(format: "json" | "csv" | "vcard", suggestedName: string): Promise<string | null>;
  /** iPhone/Android: open the camera and resolve with the scanned QR text. */
  scanSetupQr(): Promise<string>;
  /** Close the camera view if a scan is running. */
  cancelScan(): Promise<void>;
  /** iPhone: native Apple Speech voice search is usable (desktop/browser: false, mic hidden). */
  voiceSearchAvailable(): Promise<VoiceAvailability>;
  /** Start dictation; partial/final text and listening state stream to `onEvent`. */
  voiceSearchStart(onEvent: (e: VoiceEvent) => void): Promise<void>;
  /** Stop dictation now, keeping what was heard. */
  voiceSearchStop(): Promise<void>;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function createTauriBackend(): Backend {
  // Lazy-load so the browser preview never touches Tauri internals.
  const core = import("@tauri-apps/api/core");
  const call = async <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
    const { invoke } = await core;
    return invoke<T>(cmd, args);
  };
  return {
    isMock: false,
    listVaults: () => call("list_vaults"),
    knownVaults: () => call("known_vaults"),
    adoptLegacyLastVault: (path, vaultId) => call("adopt_legacy_last_vault", { path, vaultId }),
    pickVaultFile: async () => {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        directory: false,
        title: "Open an existing rContact vault",
        filters: [{ name: "rContact vault", extensions: ["vault"] }],
        pickerMode: "document",
        fileAccessMode: "copy",
      });
      return typeof picked === "string" ? picked : null;
    },
    addExistingVault: (path) => call("add_existing_vault", { path }),
    importVaultBackup: (path) => call("import_vault_backup", { path }),
    renameKnownVault: (path, label) => call("rename_known_vault", { path, label }),
    forgetVault: (path) => call("forget_vault", { path }),
    restoreVault: (path) => call("restore_vault", { path }),
    createVault: (name, password) => call("create_vault", { name, password }),
    openVault: (path, password) => call("open_vault", { path, password }),
    lockVault: () => call("lock_vault"),
    touchActivity: () => call("touch_activity"),
    onBackendLocked: async (cb) => {
      const { listen } = await import("@tauri-apps/api/event");
      return listen<string>("vault-locked", (e) => cb(e.payload));
    },
    onRemoteUpdated: async (cb) => {
      const { listen } = await import("@tauri-apps/api/event");
      return listen<RemoteUpdate>("sync-remote-updated", (e) => cb(e.payload));
    },
    onAccessLost: async (cb) => {
      const { listen } = await import("@tauri-apps/api/event");
      return listen<AccessLostNotice>("vault-access-lost", (e) => cb(e.payload));
    },
    vaultInfo: () => call("vault_info"),
    verifyVaultPassword: (password) => call("verify_vault_password", { password }),
    deleteVault: (password) => call("delete_vault", { password }),
    listContacts: (query, letter) => call("list_contacts", { query, letter }),
    getContact: (id, vaultId) => call("get_contact", { id, vaultId: vaultId ?? null }),
    saveContact: (contact) => call("save_contact", { contact }),
    trashContact: (id, vaultId) => call("trash_contact", { id, vaultId: vaultId ?? null }),
    restoreContact: (id, vaultId) => call("restore_contact", { id, vaultId: vaultId ?? null }),
    listTrashed: () => call("list_trashed"),
    purgeContact: (id, vaultId) => call("purge_contact", { id, vaultId: vaultId ?? null }),
    emptyTrash: () => call("empty_trash"),
    scanNotes: (id, vaultId) => call("scan_notes", { id, vaultId: vaultId ?? null }),
    extractCredential: (id, suggestion, vaultId) => call("extract_credential", { id, suggestion, vaultId: vaultId ?? null }),
    cleanMovedSecrets: (id, vaultId) => call("clean_moved_secrets", { id, vaultId: vaultId ?? null }),
    generatePassword: (length, symbols) => call("generate_password", { length, symbols }),
    copySecret: (text, clearAfterSecs) => call("copy_secret", { text, clearAfterSecs }),
    getLockSettings: () => call("get_lock_settings"),
    setLockSettings: (settings) => call("set_lock_settings", { settings }),
    getSecretAuthStatus: () => call("get_secret_auth_status"),
    authorizeSecretAccess: (loginId, action, password, pin) =>
      call("authorize_secret_access", { id: loginId, action, password: password ?? null, pin: pin ?? null }),
    revealLoginPassword: (contactId, loginId, historyIndex, vaultId) =>
      call("reveal_login_password", { contactId, loginId, historyIndex, vaultId: vaultId ?? null }),
    copyLoginPassword: (contactId, loginId, historyIndex, clearAfterSecs, vaultId) =>
      call("copy_login_password", { contactId, loginId, historyIndex, clearAfterSecs, vaultId: vaultId ?? null }),
    openUrl: (url) => call("open_url", { url }),
    generatePasswordWith: (options) => call("generate_password_with", { options }),
    totpCode: (secret) => call("totp_code", { secret }),
    shareTargets: () => call("share_targets"),
    shareContact: (id, targetPath, targetPassword, includeNotes, includeLogins, keepCopy, vaultId) =>
      call("share_contact", { id, targetPath, targetPassword, includeNotes, includeLogins, keepCopy, vaultId: vaultId ?? null }),
    linkTargets: () => call("link_targets"),
    linkVault: (path, password) => call("link_vault", { path, password }),
    unlinkVault: (vaultId) => call("unlink_vault", { vaultId }),
    relinkVault: (vaultId, password) => call("relink_vault", { vaultId, password }),
    exportBackup: async (suggestedName) => {
      const mobile = (await call<PlatformInfo>("platform_info")).mobile;
      const { save } = await import("@tauri-apps/plugin-dialog");
      if (mobile) {
        const staged = await call<string>("stage_export_file", {
          suggestedName,
          kind: "backup",
        });
        try {
          const dest = await save({
            title: "Save encrypted backup",
            defaultPath: suggestedName,
            filters: [{ name: "rContact vault", extensions: ["vault"] }],
          });
          await call("finish_export_file", { stagedPath: staged, destPath: dest });
          return dest;
        } catch (e) {
          await call("finish_export_file", { stagedPath: staged, destPath: null }).catch(() => {});
          throw e;
        }
      }
      const dest = await save({
        title: "Save encrypted backup",
        defaultPath: suggestedName,
        filters: [{ name: "rContact vault", extensions: ["vault"] }],
      });
      if (!dest) return null;
      await call("export_vault_backup", { destPath: dest });
      return dest;
    },
    restoreBackup: async () => {
      const picked = await (async () => {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const file = await open({
          multiple: false,
          directory: false,
          title: "Restore an encrypted rContact backup",
          filters: [{ name: "rContact vault", extensions: ["vault"] }],
          pickerMode: "document",
          fileAccessMode: "copy",
        });
        return typeof file === "string" ? file : null;
      })();
      if (!picked) return null;
      return call("import_vault_backup", { path: picked });
    },
    quickUnlockStatus: (path) => call("quick_unlock_status", { path }),
    setQuickUnlock: (enabled, password) => call("set_quick_unlock", { enabled, password }),
    quickUnlockVault: (path) => call("quick_unlock_vault", { path }),
    setUnlockPin: (password, pin) => call("set_unlock_pin", { password, pin }),
    pinUnlockVault: (path, pin) => call("pin_unlock_vault", { path, pin }),
    platformInfo: () => call("platform_info"),
    lookupAddress: (query, language) => call("lookup_address", { query, language: language ?? null }),
    appVersion: () => call("app_version"),
    checkForUpdate: () => call("check_for_update"),
    installUpdate: () => call("install_update"),
    onUpdateProgress: async (cb) => {
      const { listen } = await import("@tauri-apps/api/event");
      return listen<UpdateProgress>("update-progress", (e) => cb(e.payload));
    },
    importMdb: (sourcePath, name, password) => call("import_mdb", { sourcePath, name, password }),
    pickImportSource: async () => {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: false,
        directory: false,
        title: "Choose a METZ Phones Pro database",
        filters: [{ name: "METZ Phones database", extensions: ["mdb", "MDB"] }],
      });
      return typeof picked === "string" ? picked : null;
    },
    getSyncConfig: () => call("get_sync_config"),
    setSyncConfig: (serverUrl, token) => call("set_sync_config", { serverUrl, token }),
    syncNow: () => call("sync_now"),
    joinVault: (serverUrl, token, vaultId, password, name) =>
      call("join_vault", { serverUrl, token, vaultId, password, name }),
    changePassword: (oldPassword, newPassword) => call("change_password", { oldPassword, newPassword }),
    pairingInfo: () => call("pairing_info"),
    copyPairingCode: () => call("copy_pairing_code"),
    previewPairingCode: (code) => call("preview_pairing_code", { code }),
    joinVaultFromCode: (code, password, name) => call("join_vault_from_code", { code, password, name }),
    applyPairingCode: (code) => call("apply_pairing_code", { code }),
    applySyncInvite: (inviteCode, password) => call("apply_sync_invite", { inviteCode, password }),
    getCreatorConfig: () => call("get_creator_config"),
    setCreatorConfig: (serverUrl, token) => call("set_creator_config", { serverUrl, token }),
    clearCreatorToken: () => call("clear_creator_token"),
    createSharedVault: (name, password, label) => call("create_shared_vault", { name, password, label: label ?? null }),
    joinSharedVault: (serverUrl, joinCode, password, name, linkIntoOpen) =>
      call("join_shared_vault", { serverUrl, joinCode, password, name, linkIntoOpen }),
    listSharing: (vaultId) => call("list_sharing", { vaultId: vaultId ?? null }),
    mintMemberInvite: (label, vaultId) => call("mint_member_invite", { label: label ?? null, vaultId: vaultId ?? null }),
    revokeMemberInvite: (inviteId, vaultId) => call("revoke_member_invite", { inviteId, vaultId: vaultId ?? null }),
    revokeMemberToken: (tokenId, vaultId) => call("revoke_member_token", { tokenId, vaultId: vaultId ?? null }),
    wipeSharedVault: (vaultId) => call("wipe_shared_vault", { vaultId: vaultId ?? null }),
    exportContacts: async (format, suggestedName) => {
      const mobile = (await call<PlatformInfo>("platform_info")).mobile;
      const { save } = await import("@tauri-apps/plugin-dialog");
      const ext = format === "vcard" ? "vcf" : format;
      if (mobile) {
        const staged = await call<string>("stage_export_file", {
          suggestedName,
          kind: format,
        });
        try {
          const dest = await save({
            title: "Export contacts",
            defaultPath: suggestedName,
            filters: [{ name: format.toUpperCase(), extensions: [ext] }],
          });
          await call("finish_export_file", { stagedPath: staged, destPath: dest });
          return dest;
        } catch (e) {
          await call("finish_export_file", { stagedPath: staged, destPath: null }).catch(() => {});
          throw e;
        }
      }
      const dest = await save({
        title: "Export contacts",
        defaultPath: suggestedName,
        filters: [{ name: format.toUpperCase(), extensions: [ext] }],
      });
      if (!dest) return null;
      await call("export_contacts_file", { destPath: dest, format });
      return dest;
    },
    scanSetupQr: async () => {
      const scanner = await import("@tauri-apps/plugin-barcode-scanner");
      let perm = await scanner.checkPermissions();
      if (perm !== "granted") perm = await scanner.requestPermissions();
      if (perm !== "granted") {
        throw "Camera access is off. Allow it in Settings → rContact → Camera, or paste the setup code instead.";
      }
      const r = await scanner.scan({ windowed: true, formats: [scanner.Format.QRCode], cameraDirection: "back" });
      return r.content;
    },
    cancelScan: async () => {
      const scanner = await import("@tauri-apps/plugin-barcode-scanner");
      await scanner.cancel();
    },
    voiceSearchAvailable: () => call("voice_search_available"),
    voiceSearchStart: async (onEvent) => {
      const { Channel } = await core;
      const channel = new Channel<VoiceEvent>();
      channel.onmessage = onEvent;
      await call("voice_search_start", { onEvent: channel });
    },
    voiceSearchStop: () => call("voice_search_stop"),
  };
}

export const backend: Backend = isTauri() ? createTauriBackend() : createMockBackend();
// createMockBackend() reads ?shot=1&platform=mac|iphone so the manual can photograph the real UI.

/** Turn whatever the backend threw into a friendly message. */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}

/**
 * Same rules as the Rust `normalize_web_url` (used for the browser preview;
 * inside Tauri the Rust side validates again).
 */
export function normalizeWebUrl(input: string): string {
  const trimmed = input.trim();
  if (!trimmed) throw "No website entered.";
  const m = /^([a-zA-Z][a-zA-Z0-9+.-]*):(?!\d)/.exec(trimmed); // "host:8080" is a port, not a scheme
  if (m && !trimmed.slice(m[1].length).startsWith("://")) {
    const scheme = m[1].toLowerCase();
    if (scheme !== "http" && scheme !== "https") {
      throw `Only http:// and https:// websites can be opened (got ${scheme}:).`;
    }
  }
  const candidate = trimmed.includes("://") ? trimmed : `https://${trimmed}`;
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    throw "That doesn't look like a valid web address.";
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw `Only http:// and https:// websites can be opened (got ${parsed.protocol.replace(":", "")}:).`;
  }
  if (!parsed.hostname) throw "That doesn't look like a valid web address.";
  return parsed.href;
}

/** Browser-preview fallback for `openUrl`. */
export function openUrlInBrowser(url: string): void {
  const normalized = normalizeWebUrl(url);
  const w = window.open(normalized, "_blank", "noopener,noreferrer");
  if (w) w.opener = null;
}
