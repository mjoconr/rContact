// Browser preview backend. Synthetic demo data only — never real records.
import { openUrlInBrowser, type Backend } from "./api";
import type {
  Contact,
  ContactSummary,
  CredentialSuggestion,
  LockSettings,
  NoteScan,
  PasswordOptions,
  TotpCode,
  VaultFile,
  VaultInfo,
} from "./types";
import { DEFAULT_LOCK_SETTINGS, DEFAULT_PASSWORD_OPTIONS, PASSWORD_MASK, isMaskedPassword, newContact, newCredential } from "./types";

/** Same rule as Rust `redact::redacted`: stored login passwords never reach the UI. */
function redact(c: Contact): Contact {
  const out: Contact = JSON.parse(JSON.stringify(c));
  for (const cr of out.credentials) {
    if (cr.password) cr.password = PASSWORD_MASK;
    for (const h of cr.password_history ?? []) if (h.password) h.password = PASSWORD_MASK;
  }
  return out;
}

/** Same rule as Rust `redact::restore_masked`: masked passwords keep their stored value. */
function restoreMasked(c: Contact, prev: Contact | undefined) {
  for (const cr of c.credentials) {
    const old = prev?.credentials.find((o) => o.id === cr.id);
    if (isMaskedPassword(cr.password)) {
      if (!old) throw "A hidden login password could not be matched to the saved login. Please reopen the contact and try again.";
      cr.password = old.password;
    }
    if (cr.password_history?.some((h) => isMaskedPassword(h.password))) {
      cr.password_history = old ? JSON.parse(JSON.stringify(old.password_history ?? [])) : cr.password_history.filter((h) => !isMaskedPassword(h.password));
    }
  }
}

const DEMO_PASSWORD = "demo";

/** Screenshot / browser-preview contacts. Invented names, example.com mail, 555 phones. */
function demoContacts(): Contact[] {
  const mk = (p: Partial<Contact>): Contact => ({ ...newContact(), id: crypto.randomUUID(), ...p });
  return [
    mk({
      row_num: 1,
      company: "Northwind Traders Demo",
      last_name: "",
      first_name: "",
      phone: "555-0100",
      websites: [{ label: "Web Site", value: "https://northwind.example.com" }],
      categories: ["Suppliers"],
      note1: "Portal\nlogin: maya.chen@example.com\npassword: Demo#Pass123",
    }),
    mk({
      row_num: 2,
      company: "Mailbox Demo",
      websites: [{ label: "Web Site", value: "https://mail.example.com" }],
      credentials: [
        newCredential({
          label: "Mailbox Demo",
          url: "https://mail.example.com",
          username: "maya.chen@example.com",
          password: "Sample-Only-9x",
          totp_secret: "JBSWY3DPEHPK3PXP",
          password_history: [{ password: "Older-Sample-1", changed_at: Date.now() - 86400000 * 12 }],
        }),
      ],
    }),
    mk({
      row_num: 3,
      first_name: "Maya",
      last_name: "Chen",
      address: { label: "Main", street: "1 Sample Street", city: "Sampleton", state: "SA", zip: "5000", country: "Australia" },
      phone: "555-0101",
      phone_type: "Home",
      phones: [{ label: "Mobile", value: "555-0102" }],
      email: "maya.chen@example.com",
      categories: ["Family"],
      note1: "Prefers phone calls.",
      dates: [{ label: "Birthday", value: "1988-04-12" }],
    }),
    mk({ row_num: 4, company: "Harbor Print Demo", phone: "555-0103", note2: "Card PIN 1234" }),
    mk({ row_num: 5, first_name: "Jordan", last_name: "Hale", company: "Contoso Demo", phone: "555-0104", email: "jordan.hale@example.com" }),
    mk({ row_num: 6, company: "3D Sample Co", phone: "555-0105" }),
    mk({
      row_num: 7,
      first_name: "Samira",
      last_name: "Okonkwo",
      company: "Lumen Desk Demo",
      phone: "555-0106",
      email: "samira.okonkwo@example.com",
    }),
    mk({
      row_num: 8,
      first_name: "Pat",
      last_name: "Demo",
      phone: "555-0107",
      deleted_at: Date.now() - 86400000 * 2,
    }),
  ];
}

function companyContacts(): Contact[] {
  const mk = (p: Partial<Contact>): Contact => ({ ...newContact(), id: crypto.randomUUID(), ...p });
  return [
    mk({ row_num: 1, first_name: "Riley", last_name: "Ng", company: "Company Desk Demo", phone: "555-0201", email: "riley.ng@example.com" }),
    mk({ row_num: 2, company: "Shared Supplies Demo", phone: "555-0202" }),
  ];
}

export type MockOptions = {
  /** Manual screenshots: look like the real app, with Mac or iPhone platform flags. */
  screenshot?: boolean;
  platform?: "mac" | "iphone";
};

function readShotOptions(): MockOptions | null {
  if (typeof window === "undefined") return null;
  const q = new URLSearchParams(window.location.search);
  if (q.get("shot") !== "1") return null;
  return { screenshot: true, platform: q.get("platform") === "iphone" ? "iphone" : "mac" };
}

const KW = /(?:^|[\s,;])(password|passwd|pwd|pw|pass|pin|login|user(?:name)?)\s*(?:[:=#]|\bis\b)\s*([^\s,;]+)/gi;

export function mockScan(c: Contact): NoteScan {
  const suggestions: CredentialSuggestion[] = [];
  for (const field of ["note1", "note2"] as const) {
    let user = "";
    for (const m of c[field].matchAll(KW)) {
      const kw = m[1].toLowerCase();
      if (kw.startsWith("user") || kw === "login") {
        user = m[2];
        continue;
      }
      if (c.credentials.some((cr) => cr.password === m[2])) continue;
      suggestions.push({
        source_field: field,
        label: c.company || `${c.first_name} ${c.last_name}`.trim() || "Login",
        url: c.websites[0]?.value ?? "",
        username: user,
        password: m[2],
        is_pin: kw === "pin",
        confidence: "high",
        lines: [],
      });
      user = "";
    }
    const bare = /pin\s+(\d{4,8})/i.exec(c[field]);
    if (bare && !suggestions.some((s) => s.password === bare[1]) && !c.credentials.some((cr) => cr.password === bare[1])) {
      suggestions.push({
        source_field: field,
        label: c.company || "PIN",
        url: "",
        username: "",
        password: bare[1],
        is_pin: true,
        confidence: "high",
        lines: [],
      });
    }
  }
  let already_moved = 0;
  for (const field of ["note1", "note2"] as const) {
    for (const cr of c.credentials) if (cr.password && c[field].includes(cr.password)) already_moved++;
  }
  return { flagged: suggestions.length > 0, suggestions, already_moved };
}

/** Company (ignoring case), or the last name, else the first name, when there is no company. */
function sortKey(c: Contact): string {
  return (c.company.trim() || c.last_name.trim() || c.first_name.trim()).toLowerCase();
}

/** Same order as the app: sort key, then last name, first name (ignoring case), then id. */
function compareContacts(a: Contact, b: Contact): number {
  const ci = (s: string) => s.trim().toLowerCase();
  return (
    sortKey(a).localeCompare(sortKey(b)) ||
    ci(a.last_name).localeCompare(ci(b.last_name)) ||
    ci(a.first_name).localeCompare(ci(b.first_name)) ||
    a.id.localeCompare(b.id)
  );
}

function summary(c: Contact): ContactSummary {
  const key = sortKey(c);
  const ch = key.charAt(0).toUpperCase();
  const person = [c.last_name, c.first_name].filter(Boolean).join(", ");
  return {
    id: c.id,
    row_num: c.row_num,
    company: c.company,
    last_name: c.last_name,
    first_name: c.first_name,
    display_name: person || c.company,
    letter: /[A-Z]/.test(ch) ? ch : "#",
    phone: c.phone,
    has_logins: c.credentials.length > 0,
    login_count: c.credentials.length,
    flagged_notes: mockScan(c).flagged,
    is_conflict_copy: !!c.conflict_of,
    shared_count: c.shared_links?.length ?? 0,
    deleted_at: c.deleted_at ?? null,
    snippet: null,
    vault_id: c.vault_id,
    vault_name: "",
    linked: false,
  };
}

const rnd = (n: number) => crypto.getRandomValues(new Uint32Array(1))[0] % n;

const MOCK_WORDS =
  "apple brave cloud dance eagle fable grape honey igloo jolly koala lemon maple noble ocean panda quilt river solar tiger umbrella velvet wagon yacht zebra amber bloom candle delta ember frost garden harbor island jungle kettle lilac meadow".split(" ");

function mockGenerate(o: PasswordOptions): string {
  if (o.mode === "passphrase") {
    const n = Math.min(8, Math.max(3, o.word_count));
    const words = Array.from({ length: n }, () => {
      const w = MOCK_WORDS[rnd(MOCK_WORDS.length)];
      return o.capitalize ? w[0].toUpperCase() + w.slice(1) : w;
    });
    if (o.include_number) words[rnd(n)] += String(2 + rnd(8));
    return words.join(o.separator.slice(0, 3));
  }
  const strip = (set: string) => (o.avoid_ambiguous ? [...set].filter((c) => !"0Oo1lI".includes(c)).join("") : set);
  const sets = [
    o.lowercase && strip("abcdefghijklmnopqrstuvwxyz"),
    o.uppercase && strip("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
    o.numbers && strip("0123456789"),
    o.symbols && strip((o.custom_symbols || "").replace(/\s/g, "") || "!@#$%&*?-_+="),
  ].filter((x): x is string => !!x);
  if (sets.length === 0) sets.push(strip("abcdefghijklmnopqrstuvwxyz"));
  const all = sets.join("");
  const chars = sets.map((set) => set[rnd(set.length)]);
  while (chars.length < Math.min(64, Math.max(8, o.length))) chars.push(all[rnd(all.length)]);
  for (let i = chars.length - 1; i > 0; i--) {
    const j = rnd(i + 1);
    [chars[i], chars[j]] = [chars[j], chars[i]];
  }
  return chars.join("");
}

/** RFC 6238 in the browser preview (the app uses the Rust implementation). */
async function mockTotp(input: string): Promise<TotpCode> {
  let secret = input.trim();
  let period = 30;
  let digits = 6;
  let algo = "SHA-1";
  if (/^otpauth:\/\//i.test(secret)) {
    if (!/^otpauth:\/\/totp\//i.test(secret)) throw "only time-based (TOTP) 2FA codes are supported";
    const q = new URLSearchParams(secret.split("?")[1] ?? "");
    secret = q.get("secret") ?? "";
    period = Number(q.get("period") ?? 30) || 30;
    digits = Number(q.get("digits") ?? 6) || 6;
    algo = ({ SHA256: "SHA-256", SHA512: "SHA-512" } as Record<string, string>)[(q.get("algorithm") ?? "").toUpperCase()] ?? "SHA-1";
  }
  const clean = secret.replace(/[\s=-]/g, "").toUpperCase();
  if (!clean || /[^A-Z2-7]/.test(clean)) throw "2FA secret must be Base32 (letters A–Z and digits 2–7)";
  const bytes: number[] = [];
  let buf = 0;
  let bits = 0;
  for (const ch of clean) {
    buf = (buf << 5) | "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".indexOf(ch);
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      bytes.push((buf >> bits) & 0xff);
    }
  }
  const now = Math.floor(Date.now() / 1000);
  const counter = Math.floor(now / period);
  const msg = new ArrayBuffer(8);
  new DataView(msg).setUint32(4, counter);
  new DataView(msg).setUint32(0, Math.floor(counter / 2 ** 32));
  const key = await crypto.subtle.importKey("raw", new Uint8Array(bytes), { name: "HMAC", hash: algo }, false, ["sign"]);
  const h = new Uint8Array(await crypto.subtle.sign("HMAC", key, msg));
  const off = h[h.length - 1] & 15;
  const bin = ((h[off] & 0x7f) << 24) | (h[off + 1] << 16) | (h[off + 2] << 8) | h[off + 3];
  return {
    code: String(bin % 10 ** digits).padStart(digits, "0"),
    seconds_remaining: period - (now % period),
    period,
  };
}

function haystack(c: Contact): string {
  return [
    c.first_name, c.last_name, c.company, c.phone, c.email, c.note1, c.note2, c.address.city, c.address.street,
    ...c.categories, ...c.phones.map((p) => p.value), ...c.credentials.map((cr) => `${cr.label} ${cr.username} ${cr.url}`),
  ]
    .join(" ")
    .toLowerCase();
}

export function createMockBackend(opts?: MockOptions | null): Backend {
  const shot = opts ?? readShotOptions();
  const screenshot = !!shot?.screenshot;
  const iphone = shot?.platform === "iphone";
  const vaultFolder = screenshot
    ? iphone
      ? "/var/mobile/Containers/Data/Application/demo/vaults"
      : "/Users/demo/Library/Application Support/io.github.mjoconr.rcontact/vaults"
    : "/demo";
  const vaults = new Map<string, MockVault>();
  const addVault = (name: string, password: string, contacts: Contact[], extra?: Partial<VaultInfo> & { sync?: { url: string; token: string } | null }) => {
    const path = `${vaultFolder}/${name.replace(/[^a-z0-9]+/gi, "_")}.vault`;
    const info: VaultInfo = {
      path,
      vault_id: extra?.vault_id ?? crypto.randomUUID(),
      name,
      custom_labels: ["Custom1", "Custom2", "Custom3", "Custom4"],
      contact_count: contacts.filter((c) => !c.deleted_at).length,
      trash_count: contacts.filter((c) => c.deleted_at).length,
      has_sync: extra?.has_sync ?? false,
      sync_rejected: 0,
      quarantined: [],
      sync_role: extra?.sync_role ?? "owner",
      hide_path: extra?.hide_path ?? iphone,
    };
    vaults.set(path, { info, password, contacts: new Map(contacts.map((c) => [c.id, c])), sync: extra?.sync ?? null });
    return info;
  };
  type MockVault = { info: VaultInfo; password: string; contacts: Map<string, Contact>; sync: { url: string; token: string } | null };
  const recount = (v: MockVault) => {
    const all = [...v.contacts.values()];
    v.info.trash_count = all.filter((c) => c.deleted_at).length;
    v.info.contact_count = all.length - v.info.trash_count;
  };
  addVault(screenshot ? "Home" : "Home Contacts (demo)", DEMO_PASSWORD, demoContacts(), {
    vault_id: screenshot ? "11111111-2222-4333-8444-555555555555" : undefined,
  });
  addVault(screenshot ? "Office" : "Office Contacts (demo)", DEMO_PASSWORD, demoContacts().filter((c) => !c.deleted_at).slice(2));
  if (screenshot) {
    addVault("Company Vault", DEMO_PASSWORD, companyContacts(), {
      vault_id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
      has_sync: true,
      sync_role: "owner",
      sync: { url: "https://sync.example.com", token: "demo-not-a-real-token" },
    });
  }
  let open: string | null = null;
  /** Linked vault ids for the currently open vault (browser preview). */
  const linkedIds = new Set<string>();
  // Browser preview only: names set on this device, removed vaults and the last opened vault.
  const labels = new Map<string, string>();
  const hidden = new Set<string>();
  let lastPath: string | null = screenshot ? `${vaultFolder}/Home.vault` : null;
  const openedAt = new Map<string, number>();
  const fileOf = (v: MockVault): VaultFile => ({
    path: v.info.path,
    file_name: v.info.path.split("/").pop()!,
    label: labels.get(v.info.path) ?? v.info.name,
    vault_id: v.info.vault_id,
    last_opened: openedAt.get(v.info.path) ?? null,
    external: false,
    hidden: hidden.has(v.info.path),
  });
  const sortedFiles = () => [...vaults.values()].map(fileOf).sort((a, b) => a.label.localeCompare(b.label));
  let lockSettings: LockSettings = { ...DEFAULT_LOCK_SETTINGS };
  const cur = () => {
    if (!open) throw "Vault is locked";
    return vaults.get(open)!;
  };
  const delay = <T,>(v: T) => new Promise<T>((r) => setTimeout(() => r(v), 60));
  const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v));
  const sessionInfo = (): VaultInfo => {
    const info = clone(cur().info);
    info.linked_vaults = [...linkedIds].map((id) => {
      const lv = [...vaults.values()].find((x) => x.info.vault_id === id)!;
      return {
        vault_id: id,
        name: lv.info.name,
        unlocked: true,
        sync_role: lv.info.sync_role ?? "owner",
        has_sync: !!lv.sync,
        server_url: lv.sync?.url ?? "",
        has_token: !!lv.sync?.token,
        contact_count: lv.info.contact_count,
      };
    });
    info.link_notices = [];
    info.contact_count =
      cur().info.contact_count +
      [...linkedIds].reduce((n, id) => {
        const lv = [...vaults.values()].find((x) => x.info.vault_id === id)!;
        return n + lv.info.contact_count;
      }, 0);
    info.trash_count =
      cur().info.trash_count +
      [...linkedIds].reduce((n, id) => {
        const lv = [...vaults.values()].find((x) => x.info.vault_id === id)!;
        return n + lv.info.trash_count;
      }, 0);
    return info;
  };

  let creator: { server_url: string; token: string } | null = screenshot
    ? { server_url: "https://sync.example.com", token: "demo-creator-not-real" }
    : null;
  let quickEnabled = false;
  let pinEnabled = false;
  const sharingTokens: { id: string; label: string; role: string; created_at: number; last_used_at: number | null; revoked_at: number | null }[] = [
    { id: "tok-owner", label: "This device", role: "owner", created_at: Date.now() - 86400000 * 20, last_used_at: Date.now() - 3600000, revoked_at: null },
    { id: "tok-member", label: "Alex Demo", role: "member", created_at: Date.now() - 86400000 * 4, last_used_at: Date.now() - 7200000, revoked_at: null },
  ];
  const sharingInvites: { id: string; label: string; created_at: number; expires_at: number; redeemed_at: number | null; revoked_at: number | null }[] = [];
  const DEMO_QR =
    "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIyODAiIGhlaWdodD0iMjgwIj48cmVjdCB3aWR0aD0iMjgwIiBoZWlnaHQ9IjI4MCIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg==";

  return {
    isMock: !screenshot,
    listVaults: async () => delay(sortedFiles().filter((f) => !f.hidden)),
    knownVaults: async () => {
      const all = sortedFiles();
      const visible = all.filter((f) => !f.hidden);
      const last = open ?? (visible.some((f) => f.path === lastPath) ? lastPath : (visible[0]?.path ?? null));
      return delay({ vaults: all, last_path: last, open_path: open, folder: vaultFolder });
    },
    adoptLegacyLastVault: async () => delay(lastPath),
    pickVaultFile: async () => (screenshot ? `${vaultFolder}/Backup_Home.vault` : null),
    addExistingVault: async (path) => {
      if (!screenshot) throw "Opening vault files needs the desktop app.";
      const existing = vaults.get(path) ?? [...vaults.values()][0];
      if (!existing) throw "Vault not found";
      return delay(fileOf(existing));
    },
    importVaultBackup: async (path) => {
      if (!screenshot) throw "Restoring a backup needs the desktop or iPhone app.";
      const existing = vaults.get(path) ?? [...vaults.values()][0];
      if (!existing) throw "Vault not found";
      return delay(fileOf(existing));
    },
    renameKnownVault: async (path, label) => {
      const name = label.trim();
      if (path === open) {
        if (!name) throw "Please give the vault a name.";
        const v = cur();
        v.info.name = name;
        labels.delete(path);
        return delay(sessionInfo());
      }
      if (name) labels.set(path, name);
      else labels.delete(path);
      return delay(null);
    },
    forgetVault: async (path) => {
      if (path === open) throw "That vault is open — switch to another vault (or lock) first.";
      hidden.add(path);
      if (lastPath === path) lastPath = null;
      await delay(null);
    },
    restoreVault: async (path) => {
      hidden.delete(path);
      await delay(null);
    },
    createVault: async (name, password) => {
      const info = addVault(name, password, []);
      open = info.path;
      lastPath = open;
      linkedIds.clear();
      return delay(sessionInfo());
    },
    openVault: async (path, password) => {
      const v = vaults.get(path);
      if (!v) throw "Vault not found";
      if (v.password !== password) {
        await delay(null);
        throw "Wrong password — please try again (demo password is \"demo\")";
      }
      open = path;
      lastPath = path;
      openedAt.set(path, Date.now());
      hidden.delete(path);
      linkedIds.clear();
      recount(v);
      return delay(sessionInfo());
    },
    touchActivity: async () => {},
    onBackendLocked: async () => () => {},
    onRemoteUpdated: async () => () => {},
    lockVault: async () => {
      open = null;
      linkedIds.clear();
    },
    vaultInfo: async () => (open ? sessionInfo() : null),
    verifyVaultPassword: async (password) => {
      if (cur().password !== password) {
        await delay(null);
        throw "Incorrect master password.";
      }
      await delay(null);
    },
    deleteVault: async (password) => {
      const v = cur();
      if (v.password !== password) {
        await delay(null);
        throw "Incorrect master password.";
      }
      vaults.delete(v.info.path);
      open = null;
      await delay(null);
    },
    listContacts: async (query, letter) => {
      const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
      const rows: Contact[] = [];
      const take = (v: MockVault, linked: boolean) => {
        for (const c of v.contacts.values()) {
          if (c.deleted_at) continue;
          const s = summary(c);
          if (letter && letter !== "All" && s.letter !== letter) continue;
          if (!terms.every((t) => haystack(c).includes(t))) continue;
          rows.push({ ...c, vault_id: v.info.vault_id });
          void linked;
        }
      };
      take(cur(), false);
      for (const v of vaults.values()) {
        if (linkedIds.has(v.info.vault_id)) take(v, true);
      }
      const out = rows.sort(compareContacts).map((c) => {
        const s = summary(c);
        const owner = [...vaults.values()].find((v) => v.info.vault_id === c.vault_id);
        const linked = !!c.vault_id && c.vault_id !== cur().info.vault_id;
        return { ...s, vault_id: c.vault_id, vault_name: linked ? owner?.info.name ?? "" : "", linked };
      });
      return delay(out);
    },
    getContact: async (id, vaultId) => {
      const owner = vaultId
        ? [...vaults.values()].find((v) => v.info.vault_id === vaultId)
        : cur();
      const c = owner?.contacts.get(id) ?? [...vaults.values()].flatMap((v) => [...v.contacts.values()]).find((x) => x.id === id);
      if (!c) throw "Contact not found";
      const vid = vaultId || [...vaults.values()].find((v) => v.contacts.has(id))?.info.vault_id;
      return delay(redact({ ...c, vault_id: vid }));
    },
    saveContact: async (contact) => {
      const c = clone(contact);
      if (!c.id) c.id = crypto.randomUUID();
      c.updated_at = Date.now();
      const owner =
        (c.vault_id && [...vaults.values()].find((v) => v.info.vault_id === c.vault_id)) || cur();
      const prev = owner.contacts.get(c.id);
      restoreMasked(c, prev);
      for (const cr of c.credentials) {
        const old = prev?.credentials.find((o) => o.id === cr.id);
        if (!old) continue;
        if (!cr.password_history?.length && old.password_history?.length) cr.password_history = old.password_history;
        if (old.password && old.password !== cr.password) {
          const h = cr.password_history ?? [];
          if (h[h.length - 1]?.password !== old.password) h.push({ password: old.password, changed_at: c.updated_at });
          cr.password_history = h.slice(-20);
        }
      }
      owner.contacts.set(c.id, c);
      recount(owner);
      return delay(redact({ ...c, vault_id: owner.info.vault_id }));
    },
    trashContact: async (id, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const c = owner.contacts.get(id);
      if (!c) throw "Contact not found";
      if (!c.deleted_at) c.deleted_at = Date.now();
      recount(owner);
    },
    restoreContact: async (id, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const c = owner.contacts.get(id);
      if (!c) throw "Contact not found";
      delete c.deleted_at;
      recount(owner);
      return delay(redact({ ...c, vault_id: owner.info.vault_id }));
    },
    listTrashed: async () => {
      const rows: ContactSummary[] = [];
      const take = (v: MockVault, linked: boolean) => {
        for (const c of v.contacts.values()) {
          if (!c.deleted_at) continue;
          const s = summary(c);
          rows.push({
            ...s,
            vault_id: v.info.vault_id,
            vault_name: linked ? v.info.name : "",
            linked,
          });
        }
      };
      take(cur(), false);
      for (const v of vaults.values()) {
        if (linkedIds.has(v.info.vault_id)) take(v, true);
      }
      rows.sort((a, b) => (b.deleted_at ?? 0) - (a.deleted_at ?? 0));
      return delay(rows);
    },
    purgeContact: async (id, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const c = owner.contacts.get(id);
      if (!c) throw "Contact not found";
      if (!c.deleted_at) throw "Only contacts in Recently Deleted can be deleted permanently.";
      owner.contacts.delete(id);
      recount(owner);
    },
    emptyTrash: async () => {
      let n = 0;
      const wipe = (v: MockVault) => {
        for (const [id, c] of v.contacts) {
          if (c.deleted_at) {
            v.contacts.delete(id);
            n++;
          }
        }
        recount(v);
      };
      wipe(cur());
      for (const v of vaults.values()) {
        if (linkedIds.has(v.info.vault_id)) wipe(v);
      }
      return n;
    },
    scanNotes: async (id, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      return delay(mockScan(owner.contacts.get(id)!));
    },
    extractCredential: async (id, s, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const c = owner.contacts.get(id)!;
      const field = s.source_field === "note2" ? "note2" : "note1";
      c[field] = c[field].replace(s.password, s.label ? `[moved to Login: ${s.label}]` : "[moved to Login]");
      c.credentials.push(newCredential({ label: s.label, url: s.url, username: s.username, password: s.password, source: s.source_field, notes: s.is_pin ? "PIN" : "" }));
      return delay(redact(c));
    },
    cleanMovedSecrets: async (id, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const c = owner.contacts.get(id)!;
      for (const field of ["note1", "note2"] as const) {
        for (const cr of c.credentials) {
          if (cr.password) c[field] = c[field].split(cr.password).join(`[moved to Login: ${cr.label}]`);
        }
      }
      return delay(redact(c));
    },
    generatePassword: async (length, symbols) => {
      const sets = ["abcdefghijkmnopqrstuvwxyz", "ABCDEFGHJKLMNPQRSTUVWXYZ", "23456789", ...(symbols ? ["!@#$%&*?-_+="] : [])];
      const all = sets.join("");
      const rnd = (n: number) => crypto.getRandomValues(new Uint32Array(1))[0] % n;
      const chars = sets.map((s) => s[rnd(s.length)]);
      while (chars.length < Math.max(8, length)) chars.push(all[rnd(all.length)]);
      for (let i = chars.length - 1; i > 0; i--) {
        const j = rnd(i + 1);
        [chars[i], chars[j]] = [chars[j], chars[i]];
      }
      return chars.join("");
    },
    generatePasswordWith: async (options) => mockGenerate({ ...DEFAULT_PASSWORD_OPTIONS, ...options }),
    totpCode: (secret) => mockTotp(secret),
    shareTargets: async () =>
      delay(
        [...vaults.values()]
          .filter((v) => v.info.path !== open && !hidden.has(v.info.path))
          .map((v) => ({
            vault_id: v.info.vault_id,
            path: v.info.path,
            label: labels.get(v.info.path) ?? v.info.name,
            needs_password: !linkedIds.has(v.info.vault_id),
          })),
      ),
    shareContact: async (id, targetPath, targetPassword, includeNotes, includeLogins, keepCopy, vaultId) => {
      const srcVault =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(id)) ||
        cur();
      const src = srcVault.contacts.get(id);
      const target = vaults.get(targetPath);
      if (!src || !target) throw "Not found";
      if (srcVault.info.sync_role === "member")
        throw "Contacts in a shared member vault cannot be moved or copied out to another vault.";
      if (!linkedIds.has(target.info.vault_id) && target.password !== targetPassword)
        throw "Wrong password — please try again (demo password is \"demo\")";
      const links = src.shared_links ?? [];
      const link = links.find((l) => l.target_vault_id === target.info.vault_id);
      const prev = link ? target.contacts.get(link.target_record_id) : undefined;
      const copy: Contact = { ...clone(src), id: prev?.id ?? crypto.randomUUID(), shared_links: [] };
      if (!includeNotes) Object.assign(copy, { note1: prev?.note1 ?? "", note2: prev?.note2 ?? "", call_log: prev?.call_log ?? [] });
      if (!includeLogins) copy.credentials = prev?.credentials ?? [];
      target.contacts.set(copy.id, copy);
      recount(target);
      const newLink = {
        target_vault_id: target.info.vault_id,
        target_vault_name: target.info.name,
        target_record_id: copy.id,
        shared_at: Date.now(),
        include_notes: includeNotes,
        include_logins: includeLogins,
      };
      const result = { target_vault_name: target.info.name, moved: !keepCopy, source_removed: false };
      if (!keepCopy) {
        srcVault.contacts.delete(id);
        recount(srcVault);
        return delay({ ...result, source: null, source_removed: true });
      }
      src.shared_links = [...links.filter((l) => l !== link), newLink];
      return delay({ ...result, source: redact(src) });
    },
    exportBackup: async (suggestedName) => {
      if (!screenshot) throw "Encrypted backups need the desktop or iPhone app (this is the browser preview).";
      return delay(
        iphone
          ? `Files/${suggestedName || "Home-backup.vault"}`
          : `/Users/demo/Documents/${suggestedName || "Home-backup.vault"}`,
      );
    },
    restoreBackup: async () => {
      if (!screenshot) throw "Restoring a backup needs the desktop or iPhone app.";
      const existing = [...vaults.values()][0];
      if (!existing) throw "Vault not found";
      return delay(fileOf(existing));
    },
    quickUnlockStatus: async () =>
      screenshot
        ? { supported: true, enabled: quickEnabled, pin_enabled: pinEnabled, biometric: iphone ? "Face ID" : "Touch ID" }
        : { supported: false, enabled: false, pin_enabled: false, biometric: null },
    setQuickUnlock: async (enabled, password) => {
      if (!screenshot) throw "Quick Unlock needs the desktop app (this is the browser preview).";
      if (enabled && password !== cur().password) throw "Wrong password — please try again (demo password is \"demo\")";
      quickEnabled = enabled;
    },
    quickUnlockVault: async (path) => {
      if (!screenshot) throw "Quick Unlock needs the desktop app (this is the browser preview).";
      const v = vaults.get(path);
      if (!v) throw "Vault not found";
      open = path;
      lastPath = path;
      openedAt.set(path, Date.now());
      hidden.delete(path);
      linkedIds.clear();
      recount(v);
      return delay(sessionInfo());
    },
    setUnlockPin: async (password, pin) => {
      if (!screenshot) throw "PIN unlock needs the desktop or iPhone app (this is the browser preview).";
      if (pin && password !== cur().password) throw "Wrong password — please try again (demo password is \"demo\")";
      pinEnabled = !!pin;
    },
    pinUnlockVault: async (path, pin) => {
      if (!screenshot) throw "PIN unlock needs the desktop or iPhone app (this is the browser preview).";
      if (pin.length < 4) throw "Wrong PIN";
      const v = vaults.get(path);
      if (!v) throw "Vault not found";
      open = path;
      lastPath = path;
      openedAt.set(path, Date.now());
      hidden.delete(path);
      linkedIds.clear();
      recount(v);
      return delay(sessionInfo());
    },
    platformInfo: async () =>
      screenshot
        ? iphone
          ? { kind: "mobile", os: "ios", mobile: true }
          : { kind: "desktop", os: "macos", mobile: false }
        : { kind: "desktop", os: "browser", mobile: false },
    lookupAddress: async (query) => {
      const q = query.trim();
      if (!q) throw "Type part of an address to look up.";
      // Synthetic results only: the browser preview never contacts a lookup service.
      return [
        { display_name: "1, Example Street, Sampleton, South Australia, 5000, Australia", street: "1 Example Street", city: "Sampleton", state: "SA", zip: "5000", country: "Australia" },
        { display_name: "1, Example Road, Testville, Victoria, 3000, Australia", street: "1 Example Road", city: "Testville", state: "VIC", zip: "3000", country: "Australia" },
      ];
    },
    appVersion: async () => (screenshot ? "1.0.11" : "0.0.0-preview"),
    checkForUpdate: async () =>
      screenshot
        ? { available: false, configured: true, current_version: "1.0.11", message: "rContact is up to date." }
        : {
            available: false,
            configured: false,
            current_version: "0.0.0-preview",
            message: "Auto-updates aren't configured in this dev build.",
          },
    installUpdate: async () => {
      throw new Error("Auto-updates aren't configured in this dev build.");
    },
    onUpdateProgress: async () => () => {},
    openUrl: async (url) => {
      openUrlInBrowser(url);
    },
    copySecret: async (text, secs) => {
      await navigator.clipboard?.writeText(text);
      setTimeout(async () => {
        try {
          if ((await navigator.clipboard.readText()) === text) await navigator.clipboard.writeText("");
        } catch {
          /* browser may refuse clipboard reads */
        }
      }, secs * 1000);
    },
    getLockSettings: async () => ({ ...lockSettings }),
    setLockSettings: async (s) => {
      const clamp = (n: number) => Math.max(1, Math.min(240, Math.round(n) || 1));
      lockSettings = { lock_mode: s.lock_mode, auto_lock_minutes: clamp(s.auto_lock_minutes), secret_unlock_minutes: clamp(s.secret_unlock_minutes) };
      return { ...lockSettings };
    },
    // Browser preview: the demo password opened the vault, so saved passwords are available
    // (the desktop / iPhone / iPad apps enforce the real Face ID / Touch ID / PIN / password gate in Rust).
    getSecretAuthStatus: async () => ({
      mode: "password",
      fast_unlock_available: false,
      unlocked_remaining_secs: lockSettings.secret_unlock_minutes * 60,
      secret_unlock_minutes: lockSettings.secret_unlock_minutes,
      label: null,
    }),
    authorizeSecretAccess: async (_loginId, _action, password) => {
      if (password !== undefined && password !== cur().password) throw "Wrong password — please try again.";
      return {
        mode: "password",
        fast_unlock_available: false,
        unlocked_remaining_secs: lockSettings.secret_unlock_minutes * 60,
        secret_unlock_minutes: lockSettings.secret_unlock_minutes,
        label: null,
      };
    },
    revealLoginPassword: async (contactId, loginId, historyIndex, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(contactId)) ||
        cur();
      const cr = owner.contacts.get(contactId)?.credentials.find((x) => x.id === loginId);
      const pw = historyIndex === null ? cr?.password : cr?.password_history?.[historyIndex]?.password;
      if (pw === undefined) throw "Login not found — please save the contact first.";
      return delay(pw);
    },
    copyLoginPassword: async (contactId, loginId, historyIndex, secs, vaultId) => {
      const owner =
        (vaultId && [...vaults.values()].find((v) => v.info.vault_id === vaultId)) ||
        [...vaults.values()].find((v) => v.contacts.has(contactId)) ||
        cur();
      const cr = owner.contacts.get(contactId)?.credentials.find((x) => x.id === loginId);
      const pw = historyIndex === null ? cr?.password : cr?.password_history?.[historyIndex]?.password;
      if (!pw) throw "This login has no password saved.";
      await navigator.clipboard?.writeText(pw);
      setTimeout(async () => {
        try {
          if ((await navigator.clipboard.readText()) === pw) await navigator.clipboard.writeText("");
        } catch {
          /* browser may refuse clipboard reads */
        }
      }, secs * 1000);
    },
    importMdb: async (_sourcePath, name, password) => {
      if (!screenshot) throw "Importing .MDB files needs the desktop app (this is the browser preview).";
      const info = addVault(name, password, demoContacts().filter((c) => !c.deleted_at));
      open = info.path;
      lastPath = open;
      linkedIds.clear();
      return delay({
        vault: sessionInfo(),
        stats: {
          signature: "Standard Jet DB",
          version: "8.00",
          contacts: 6,
          categories: 2,
          phones: 8,
          emails: 3,
          addresses: 1,
          dates: 1,
          websites: 2,
          extra_fields: 0,
          call_log_entries: 0,
          orphaned_rows: 0,
          flagged_notes: 1,
          suggested_logins: 1,
        },
      });
    },
    pickImportSource: async () => (screenshot ? "/Users/demo/Documents/family-phones.MDB" : null),
    getSyncConfig: async () => {
      const s = cur().sync;
      return s ? { server_url: s.url, has_token: !!s.token } : null;
    },
    setSyncConfig: async (url, token) => {
      cur().sync = { url, token };
      cur().info.has_sync = true;
    },
    syncNow: async () => {
      if (!cur().sync) throw "Sync is not set up for this vault yet";
      return delay({ pulled: 0, pushed: 0, applied: 0, merged: 0, conflicts: 0, conflict_copies: 0, rejected: 0, retries: 0, latest_seq: 0 });
    },
    joinVault: async (serverUrl, token, vaultId, password, name) => {
      if (!screenshot) throw "Joining a synced vault needs the desktop or iPhone app.";
      const info = addVault(name || "Home", password, demoContacts().filter((c) => !c.deleted_at), {
        vault_id: vaultId,
        has_sync: true,
        sync: { url: serverUrl, token },
      });
      open = info.path;
      lastPath = open;
      linkedIds.clear();
      return delay(sessionInfo());
    },
    pairingInfo: async () => {
      if (!screenshot) throw "Pairing needs the desktop app (this is the browser preview).";
      const s = cur().sync;
      if (!s) throw "Save the sync server address and token first.";
      return delay({ qr: DEMO_QR, vault_name: cur().info.name, server_url: s.url });
    },
    copyPairingCode: async () => {
      if (!screenshot) throw "Pairing needs the desktop app (this is the browser preview).";
      const s = cur().sync;
      if (!s) throw "Save the sync server address and token first.";
      const code = `rcontact://pair?url=${encodeURIComponent(s.url)}&vault=${cur().info.vault_id}&name=${encodeURIComponent(cur().info.name)}&token=demo-not-a-real-token`;
      await navigator.clipboard?.writeText(code);
    },
    previewPairingCode: async (code) => {
      let u: URL;
      try {
        u = new URL(code.trim());
      } catch {
        throw "That isn't an rContact setup code";
      }
      if (u.protocol !== "rcontact:" || u.hostname !== "pair") throw "That isn't an rContact setup code";
      return {
        server_url: u.searchParams.get("url") ?? "",
        vault_id: u.searchParams.get("vault") ?? "",
        vault_name: u.searchParams.get("name") || "Synced vault",
      };
    },
    joinVaultFromCode: async (code, password, name) => {
      if (!screenshot) throw "Joining a synced vault needs the desktop or iPhone app.";
      const preview = await (async () => {
        const u = new URL(code.trim());
        return {
          server_url: u.searchParams.get("url") ?? "https://sync.example.com",
          vault_id: u.searchParams.get("vault") ?? "11111111-2222-4333-8444-555555555555",
          vault_name: u.searchParams.get("name") || "Home",
        };
      })();
      const info = addVault(name || preview.vault_name, password, demoContacts().filter((c) => !c.deleted_at), {
        vault_id: preview.vault_id,
        has_sync: true,
        sync: { url: preview.server_url, token: "demo-not-a-real-token" },
      });
      open = info.path;
      lastPath = open;
      linkedIds.clear();
      return delay(sessionInfo());
    },
    applyPairingCode: async (code) => {
      if (!screenshot) throw "Pairing needs the desktop app (this is the browser preview).";
      const u = new URL(code.trim());
      cur().sync = { url: u.searchParams.get("url") ?? "https://sync.example.com", token: "demo-not-a-real-token" };
      cur().info.has_sync = true;
    },
    applySyncInvite: async (inviteCode, password) => {
      if (!screenshot) throw "Invite codes need the desktop or iPhone app (this is the browser preview).";
      if (password !== cur().password) throw "Wrong password — please try again (demo password is \"demo\")";
      if (!inviteCode.trim().startsWith("rvault-invite:")) throw "That isn't an invite code.";
      cur().info.vault_id = "99999999-aaaa-4bbb-8ccc-dddddddddddd";
      cur().info.has_sync = true;
      cur().sync = { url: "https://sync.example.com", token: "demo-not-a-real-token" };
      return delay({
        invite: { server_url: "https://sync.example.com", vault_id: cur().info.vault_id, label: "Home sync" },
        vault: sessionInfo(),
        report: { pulled: 0, pushed: cur().info.contact_count, applied: 0, merged: 0, conflicts: 0, conflict_copies: 0, rejected: 0, retries: 0, latest_seq: 1 },
        sync_error: null,
      });
    },
    onAccessLost: async () => () => {},
    getCreatorConfig: async () =>
      creator ? { server_url: creator.server_url, has_token: !!creator.token } : { server_url: screenshot ? "https://sync.example.com" : "", has_token: false },
    setCreatorConfig: async (serverUrl, token) => {
      if (!screenshot) throw "Creator tokens need the desktop or iPhone app.";
      creator = { server_url: serverUrl, token: token || creator?.token || "demo-creator-not-real" };
      return { server_url: creator.server_url, has_token: true };
    },
    clearCreatorToken: async () => {
      creator = creator ? { server_url: creator.server_url, token: "" } : null;
      return { server_url: creator?.server_url ?? "", has_token: false };
    },
    createSharedVault: async (name, password) => {
      if (!screenshot) throw "Creating a shared vault on the server needs the desktop or iPhone app.";
      const info = addVault(name, password, [], {
        has_sync: true,
        sync_role: "owner",
        sync: { url: creator?.server_url || "https://sync.example.com", token: "demo-not-a-real-token" },
      });
      open = info.path;
      lastPath = open;
      linkedIds.clear();
      return delay(sessionInfo());
    },
    joinSharedVault: async (serverUrl, joinCode, password, name, linkIntoOpen) => {
      if (!screenshot) throw "Joining a shared vault needs the desktop or iPhone app.";
      if (!joinCode.trim().startsWith("rvault-join:")) throw "That isn't a member invite code.";
      const info = addVault(name || "Company Vault", password, companyContacts(), {
        has_sync: true,
        sync_role: "member",
        hide_path: true,
        sync: { url: serverUrl, token: "demo-not-a-real-token" },
      });
      if (linkIntoOpen && open) linkedIds.add(info.vault_id);
      else {
        open = info.path;
        lastPath = open;
        linkedIds.clear();
      }
      return delay(sessionInfo());
    },
    listSharing: async () => delay({ tokens: sharingTokens.filter((t) => !t.revoked_at), invites: sharingInvites.filter((i) => !i.revoked_at) }),
    mintMemberInvite: async (label) => {
      if (!screenshot) throw "Member invites need the desktop or iPhone app.";
      const inv = {
        id: crypto.randomUUID(),
        label: label || "Alex Demo",
        created_at: Date.now(),
        expires_at: Date.now() + 86400000,
        redeemed_at: null,
        revoked_at: null,
      };
      sharingInvites.push(inv);
      return delay({ invite_id: inv.id, code: "rvault-join:v1:demo-invite-not-real", label: inv.label, expires_at: inv.expires_at });
    },
    revokeMemberInvite: async (inviteId) => {
      const inv = sharingInvites.find((i) => i.id === inviteId);
      if (inv) inv.revoked_at = Date.now();
      return delay({ tokens: sharingTokens.filter((t) => !t.revoked_at), invites: sharingInvites.filter((i) => !i.revoked_at) });
    },
    revokeMemberToken: async (tokenId) => {
      const tok = sharingTokens.find((t) => t.id === tokenId);
      if (tok) tok.revoked_at = Date.now();
      return delay({ tokens: sharingTokens.filter((t) => !t.revoked_at), invites: sharingInvites.filter((i) => !i.revoked_at) });
    },
    wipeSharedVault: async () => {
      if (!screenshot) throw "Wiping a shared vault needs the desktop or iPhone app.";
      const v = cur();
      vaults.delete(v.info.path);
      open = null;
    },
    exportContacts: async (format, suggestedName) => {
      if (!screenshot) throw "Export needs the desktop or iPhone app (this is the browser preview).";
      const name = suggestedName || `Home.${format === "vcard" ? "vcf" : format}`;
      return delay(iphone ? `Files/${name}` : `/Users/demo/Documents/${name}`);
    },
    scanSetupQr: async () => {
      if (!screenshot || !iphone) throw "Scanning needs the iPhone app — paste the setup code instead.";
      return "rcontact://pair?url=https%3A%2F%2Fsync.example.com&vault=11111111-2222-4333-8444-555555555555&name=Home&token=demo-not-a-real-token";
    },
    cancelScan: async () => {},
    voiceSearchAvailable: async () =>
      screenshot && iphone ? { available: true } : { available: false, reason: "Voice search needs the iPhone app." },
    voiceSearchStart: async () => {
      throw "Voice search needs the iPhone app.";
    },
    voiceSearchStop: async () => {},
    changePassword: async (oldPw, newPw) => {
      if (cur().password !== oldPw) throw "Wrong password";
      cur().password = newPw;
    },
    linkTargets: async () =>
      delay(
        [...vaults.values()]
          .filter((v) => v.info.path !== open && !linkedIds.has(v.info.vault_id) && !hidden.has(v.info.path))
          .map((v) => ({ vault_id: v.info.vault_id, path: v.info.path, label: labels.get(v.info.path) ?? v.info.name })),
      ),
    linkVault: async (path, password) => {
      const v = vaults.get(path);
      if (!v) throw "Vault not found";
      if (v.password !== password) throw "Wrong password — please try again (demo password is \"demo\")";
      if (v.info.path === open) throw "A vault cannot be linked to itself.";
      linkedIds.add(v.info.vault_id);
      return delay(sessionInfo());
    },
    unlinkVault: async (vaultId) => {
      linkedIds.delete(vaultId);
      return delay(sessionInfo());
    },
    relinkVault: async (vaultId, password) => {
      const v = [...vaults.values()].find((x) => x.info.vault_id === vaultId);
      if (!v) throw "That vault is not on this device.";
      if (v.password !== password) throw "Wrong password — please try again (demo password is \"demo\")";
      linkedIds.add(vaultId);
      return delay(sessionInfo());
    },
  };
}
