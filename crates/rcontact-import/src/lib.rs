//! METZ Phones Pro v8.00 importer.
//!
//! Source tables (Jet 4.0 `.MDB`, `status.signature = "METZPHO"`, `version = 800`):
//! `main`, `metatable`, `metavalues`, `contacts`, `status`.
//!
//! Two input paths:
//! * [`read_mdb`] – shells out to `mdb-export` (mdbtools) and parses its CSV in
//!   memory (nothing is written to disk in plaintext).
//! * [`read_csv_dir`] – a directory with `main.csv`, `metatable.csv`, … (handy
//!   for tests and for machines without mdbtools).
//!
//! [`convert`] turns the raw tables into [`rcontact_core::Contact`]s and
//! [`import_into_vault`] writes them into an encrypted vault.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use rcontact_core::{scanner, Address, CallLogEntry, Contact, LabeledValue, Vault, VaultMeta};
use serde::{Deserialize, Serialize};

pub const METZ_SIGNATURE: &str = "METZPHO";
pub const METZ_VERSION: i64 = 800;
pub const TABLES: [&str; 5] = ["main", "metatable", "metavalues", "contacts", "status"];

pub const GROUP_CATEGORIES: i64 = 1000;
pub const GROUP_PHONES: i64 = 1001;
pub const GROUP_EMAIL: i64 = 1002;
pub const GROUP_ADDRESSES: i64 = 1003;
pub const GROUP_DATES: i64 = 1004;
pub const GROUP_WEBSITE: i64 = 2032;

// `metavalues.subfield` codes, confirmed against Office.MDB (`--inspect`).
/// 1001: the phone number itself.
pub const SUB_PHONE_NUMBER: i64 = 0;
/// 1001: phone extension.
pub const SUB_PHONE_EXT: i64 = 2024;
/// 1003 address parts.
pub const SUB_ADDR_STREET: i64 = 3007;
pub const SUB_ADDR_CITY: i64 = 3001;
pub const SUB_ADDR_STATE: i64 = 3006;
pub const SUB_ADDR_ZIP: i64 = 3011;
pub const SUB_ADDR_COUNTRY: i64 = 3003;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("mdb-export not found — install mdbtools (macOS: `brew install mdbtools`, Debian/Ubuntu: `apt install mdbtools`) or set RCONTACT_MDB_EXPORT")]
    MdbToolsMissing,
    #[error("mdb-export failed for table {table}: {message}")]
    MdbExport { table: String, message: String },
    #[error("missing required table `{0}`")]
    MissingTable(String),
    #[error("not a METZ Phones Pro v8 database (signature {signature:?}, version {version:?}); use --force to import anyway")]
    WrongSignature { signature: String, version: String },
    #[error("csv error: {0}")]
    Csv(#[from] csv::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("vault error: {0}")]
    Vault(#[from] rcontact_core::Error),
}

pub type Row = HashMap<String, String>;

/// Raw tables, column names lower-cased.
#[derive(Debug, Default, Clone)]
pub struct RawTables {
    pub main: Vec<Row>,
    pub metatable: Vec<Row>,
    pub metavalues: Vec<Row>,
    pub contacts: Vec<Row>,
    pub status: Vec<Row>,
}

impl RawTables {
    fn table_mut(&mut self, name: &str) -> &mut Vec<Row> {
        match name {
            "main" => &mut self.main,
            "metatable" => &mut self.metatable,
            "metavalues" => &mut self.metavalues,
            "contacts" => &mut self.contacts,
            _ => &mut self.status,
        }
    }
}

/// Non-sensitive import counts (safe to print / log).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportStats {
    pub signature: String,
    pub version: String,
    pub contacts: usize,
    pub categories: usize,
    pub phones: usize,
    pub emails: usize,
    pub addresses: usize,
    pub dates: usize,
    pub websites: usize,
    pub extra_fields: usize,
    pub call_log_entries: usize,
    pub orphaned_rows: usize,
    /// Dynamic addresses/phones dropped because they repeat the main record's
    /// primary address / phone (+ext).
    pub duplicates_skipped: usize,
    pub flagged_notes: usize,
    pub suggested_logins: usize,
}

#[derive(Debug, Clone)]
pub struct ImportResult {
    pub meta: VaultMeta,
    pub contacts: Vec<Contact>,
    pub stats: ImportStats,
}

// ------------------------------------------------------------------ reading

/// Parse CSV (with header row) into rows keyed by lower-case column name.
pub fn parse_csv<R: Read>(reader: R) -> Result<Vec<Row>, ImportError> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(reader);
    let headers: Vec<String> = rdr
        .headers()?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let mut rows = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let mut row = Row::new();
        for (i, h) in headers.iter().enumerate() {
            row.insert(h.clone(), rec.get(i).unwrap_or("").to_string());
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Read `<table>.csv` files from a directory (case-insensitive file names).
/// `main.csv` and `status.csv` are required; the others are optional.
pub fn read_csv_dir(dir: &Path) -> Result<RawTables, ImportError> {
    let mut files: HashMap<String, PathBuf> = HashMap::new();
    for entry in std::fs::read_dir(dir)? {
        let p = entry?.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            files.insert(name.to_lowercase(), p);
        }
    }
    let mut raw = RawTables::default();
    for t in TABLES {
        match files.get(&format!("{t}.csv")) {
            Some(p) => *raw.table_mut(t) = parse_csv(std::fs::File::open(p)?)?,
            None if t == "main" || t == "status" => {
                return Err(ImportError::MissingTable(t.into()))
            }
            None => {}
        }
    }
    Ok(raw)
}

/// Locate `mdb-export`: `$RCONTACT_MDB_EXPORT`, then `PATH`, then the usual
/// Homebrew / MacPorts / Linux locations (GUI apps on macOS don't get your shell PATH).
pub fn find_mdb_export() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RCONTACT_MDB_EXPORT") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let exe = if cfg!(windows) {
        "mdb-export.exe"
    } else {
        "mdb-export"
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for d in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/local/bin",
        "/usr/bin",
        "C:\\Program Files\\mdbtools",
        "C:\\msys64\\mingw64\\bin",
    ] {
        dirs.push(PathBuf::from(d));
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

/// Export one table with `mdb-export` straight into memory.
pub fn export_table(mdb_export: &Path, mdb: &Path, table: &str) -> Result<Vec<Row>, ImportError> {
    let out = Command::new(mdb_export)
        .args(["-D", "%Y-%m-%d", "-T", "%Y-%m-%d %H:%M:%S", "-b", "strip"])
        .arg(mdb)
        .arg(table)
        .output()?;
    if !out.status.success() {
        // stderr from mdbtools only contains table/file names, never row data.
        let msg = String::from_utf8_lossy(&out.stderr)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        return Err(ImportError::MdbExport {
            table: table.into(),
            message: msg,
        });
    }
    parse_csv(out.stdout.as_slice())
}

/// Read all METZ tables from an Access `.MDB` file via mdbtools.
pub fn read_mdb(mdb: &Path) -> Result<RawTables, ImportError> {
    if !mdb.is_file() {
        return Err(ImportError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "MDB file not found",
        )));
    }
    // Absolute, canonical path: a file name starting with '-' can never be
    // mistaken for an mdb-export option.
    let mdb = &mdb.canonicalize()?;
    let tool = find_mdb_export().ok_or(ImportError::MdbToolsMissing)?;
    let mut raw = RawTables::default();
    for t in TABLES {
        match export_table(&tool, mdb, t) {
            Ok(rows) => *raw.table_mut(t) = rows,
            Err(e) if t == "main" || t == "status" => return Err(e),
            Err(_) => {} // optional table (e.g. empty / missing contacts)
        }
    }
    Ok(raw)
}

// ------------------------------------------------------------------ converting

fn s(row: &Row, key: &str) -> String {
    row.get(key)
        .map(|v| v.trim_end_matches(['\0']).trim().to_string())
        .unwrap_or_default()
}

fn int(row: &Row, key: &str) -> i64 {
    let v = s(row, key);
    v.parse::<i64>()
        .or_else(|_| v.parse::<f64>().map(|f| f as i64))
        .unwrap_or(0)
}

/// Normalise METZ REAL contact ids ("12", "12.0", "1.2E+1") to one key.
fn id_key(v: &str) -> Option<String> {
    let f: f64 = v.trim().parse().ok()?;
    Some(format!("{f}"))
}

/// Deterministic UUID per source contact so re-importing is stable.
pub fn contact_uuid(source: &str, contactid: &str) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        format!("metz:{source}:{contactid}").as_bytes(),
    )
    .to_string()
}

#[derive(Debug, Clone)]
struct MetaDef {
    group: i64,
    name: String,
}

/// Place an address sub-field. Unknown codes are kept verbatim in
/// [`AddressParts::unknown`] so nothing is lost.
fn address_slot(addr: &mut AddressParts, subfield: i64, value: String) {
    let slot = match subfield {
        SUB_ADDR_STREET => &mut addr.address.street,
        SUB_ADDR_CITY => &mut addr.address.city,
        SUB_ADDR_STATE => &mut addr.address.state,
        SUB_ADDR_ZIP => &mut addr.address.zip,
        SUB_ADDR_COUNTRY => &mut addr.address.country,
        _ => {
            addr.unknown.push((subfield, value));
            return;
        }
    };
    // Repeated rows for the same part: keep both, separated by a newline.
    if !slot.is_empty() && *slot != value {
        slot.push('\n');
        slot.push_str(&value);
    } else if slot.is_empty() {
        *slot = value;
    }
}

#[derive(Debug, Default)]
struct AddressParts {
    address: Address,
    unknown: Vec<(i64, String)>,
}

/// One (contact, metatable entry) phone: number + optional extension.
#[derive(Debug, Clone, Default)]
struct PhoneParts {
    label: String,
    kind: PhoneKind,
    numbers: Vec<String>,
    exts: Vec<String>,
    unknown: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum PhoneKind {
    #[default]
    Phone,
    Email,
    Website,
}

fn phone_kind(label: &str) -> PhoneKind {
    let l = label.to_lowercase();
    if l.contains("email") || l.contains("e-mail") {
        PhoneKind::Email
    } else if l.contains("www") || l.contains("web") {
        PhoneKind::Website
    } else {
        PhoneKind::Phone
    }
}

/// Whitespace-collapsed, case-insensitive comparison key.
fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Phone comparison key: digits and letters only (ignores spaces, (), -, .).
fn norm_phone(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn address_key(a: &Address) -> [String; 5] {
    [&a.street, &a.city, &a.state, &a.zip, &a.country].map(|x| norm(x))
}

/// Convert raw METZ tables into contacts. `source_name` (e.g. "Home Contacts")
/// seeds deterministic ids. `force` skips the signature check.
pub fn convert(
    raw: &RawTables,
    source_name: &str,
    force: bool,
) -> Result<ImportResult, ImportError> {
    let status = raw.status.first().cloned().unwrap_or_default();
    let signature = s(&status, "signature");
    let version = s(&status, "version");
    let version_ok = version
        .parse::<f64>()
        .map(|v| v as i64 == METZ_VERSION)
        .unwrap_or(false);
    if !force && (signature != METZ_SIGNATURE || !version_ok) {
        return Err(ImportError::WrongSignature { signature, version });
    }
    let mut stats = ImportStats {
        signature: signature.clone(),
        version: version.clone(),
        ..Default::default()
    };

    let custom_labels: Vec<String> = (1..=4)
        .map(|i| {
            let v = s(&status, &format!("custom{i}"));
            if v.is_empty() {
                format!("Custom{i}")
            } else {
                v
            }
        })
        .collect();

    let defs: HashMap<i64, MetaDef> = raw
        .metatable
        .iter()
        .map(|r| {
            (
                int(r, "metatableid"),
                MetaDef {
                    group: int(r, "metagroup"),
                    name: s(r, "metaname"),
                },
            )
        })
        .collect();
    let label_of = |v: &str| -> String {
        match v.trim().parse::<i64>().ok().and_then(|id| defs.get(&id)) {
            Some(d) => d.name.clone(),
            None => v.trim().to_string(),
        }
    };

    // --- main
    let mut contacts: Vec<Contact> = Vec::with_capacity(raw.main.len());
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for r in &raw.main {
        let cid = s(r, "contactid");
        let Some(key) = id_key(&cid) else { continue };
        let c = Contact {
            id: contact_uuid(source_name, &key),
            legacy_id: key.parse().ok(),
            row_num: s(r, "rownum").parse::<f64>().ok().map(|f| f as i64),
            created: s(r, "created"),
            created_by: s(r, "createdby"),
            modified: s(r, "modified"),
            modified_by: s(r, "modifiedby"),
            salutation: s(r, "salutation"),
            prefix: s(r, "prefix"),
            first_name: s(r, "firstname"),
            middle_name: s(r, "middlename"),
            last_name: s(r, "lastname"),
            suffix: s(r, "suffix"),
            title: s(r, "title"),
            company: s(r, "company"),
            department: s(r, "department"),
            address: Address {
                label: "Main".into(),
                street: s(r, "street"),
                city: s(r, "city"),
                state: s(r, "state"),
                zip: s(r, "zip"),
                country: s(r, "country"),
            },
            phone: s(r, "phone"),
            phone_ext: s(r, "phoneext"),
            phone_type: label_of(&s(r, "phonetype")),
            fax: s(r, "fax"),
            email: s(r, "email"),
            email_type: label_of(&s(r, "emailtype")),
            email_flags: int(r, "emailflags"),
            flags: int(r, "flags"),
            custom: (1..=4).map(|i| s(r, &format!("custom{i}"))).collect(),
            note1: s(r, "note1"),
            note2: s(r, "note2"),
            ..Default::default()
        };
        by_key.insert(key, contacts.len());
        contacts.push(c);
    }

    // --- metavalues
    // Order-preserving grouping by (contact, metatableid): one phone or one
    // address is spread over several rows distinguished by `subfield`.
    let mut addresses: Vec<((usize, i64), AddressParts)> = Vec::new();
    let mut phones: Vec<((usize, i64), PhoneParts)> = Vec::new();
    let mut categories_seen: HashSet<String> = HashSet::new();
    for r in &raw.metavalues {
        let Some(&idx) = id_key(&s(r, "contactid")).and_then(|k| by_key.get(&k)) else {
            stats.orphaned_rows += 1;
            continue;
        };
        let metatable_id = int(r, "metatableid");
        let subfield = int(r, "subfield");
        let def = defs.get(&metatable_id);
        let mut group = int(r, "fieldgroup");
        if ![
            GROUP_CATEGORIES,
            GROUP_PHONES,
            GROUP_EMAIL,
            GROUP_ADDRESSES,
            GROUP_DATES,
            GROUP_WEBSITE,
        ]
        .contains(&group)
        {
            if let Some(d) = def {
                group = d.group;
            }
        }
        let label = def.map(|d| d.name.clone()).unwrap_or_default();
        let value = s(r, "metavalue");
        let c = &mut contacts[idx];
        match group {
            GROUP_CATEGORIES => {
                let name = if label.is_empty() { value } else { label };
                if !name.is_empty() && !c.categories.contains(&name) {
                    categories_seen.insert(name.clone());
                    c.categories.push(name);
                }
            }
            _ if value.is_empty() => {}
            GROUP_PHONES => {
                let key = (idx, metatable_id);
                let pos = match phones.iter().position(|(k, _)| *k == key) {
                    Some(p) => p,
                    None => {
                        phones.push((
                            key,
                            PhoneParts {
                                kind: phone_kind(&label),
                                label: if label.is_empty() {
                                    "Other".into()
                                } else {
                                    label
                                },
                                ..Default::default()
                            },
                        ));
                        phones.len() - 1
                    }
                };
                let p = &mut phones[pos].1;
                match subfield {
                    SUB_PHONE_NUMBER => p.numbers.push(value),
                    SUB_PHONE_EXT => p.exts.push(value),
                    other => p.unknown.push((other, value)),
                }
            }
            GROUP_EMAIL => c.emails.push(LabeledValue::new(label, value)),
            GROUP_ADDRESSES => {
                let key = (idx, metatable_id);
                let pos = match addresses.iter().position(|(k, _)| *k == key) {
                    Some(p) => p,
                    None => {
                        addresses.push((
                            key,
                            AddressParts {
                                address: Address {
                                    label: if label.is_empty() {
                                        "Address".into()
                                    } else {
                                        label
                                    },
                                    ..Default::default()
                                },
                                ..Default::default()
                            },
                        ));
                        addresses.len() - 1
                    }
                };
                address_slot(&mut addresses[pos].1, subfield, value);
            }
            GROUP_DATES => c.dates.push(LabeledValue::new(label, value)),
            GROUP_WEBSITE => c.websites.push(LabeledValue::new(
                if label.is_empty() {
                    "Web Site".into()
                } else {
                    label
                },
                value,
            )),
            other => c.extra_fields.push(LabeledValue::new(
                if label.is_empty() {
                    format!("Field {other}")
                } else {
                    label
                },
                value,
            )),
        }
    }

    // --- phones (+ extensions), dropping repeats of the main primary phone
    for ((idx, _), p) in phones {
        let c = &mut contacts[idx];
        let primary = (norm_phone(&c.phone), norm_phone(&c.phone_ext));
        let ext = p.exts.join(", ");
        let mut numbers = p.numbers.clone();
        if numbers.is_empty() && !ext.is_empty() {
            // Extension row without a number row: keep the extension visible.
            numbers.push(String::new());
        }
        for n in &numbers {
            // Same number and same extension (or no extension recorded on the
            // dynamic entry) = a repeat of the main record's primary phone.
            let is_primary = !primary.0.is_empty()
                && norm_phone(n) == primary.0
                && (ext.is_empty() || norm_phone(&ext) == primary.1);
            if is_primary {
                stats.duplicates_skipped += 1;
                continue;
            }
            let lv = LabeledValue {
                label: p.label.clone(),
                value: n.clone(),
                ext: ext.clone(),
            };
            match p.kind {
                PhoneKind::Email => c.emails.push(lv),
                PhoneKind::Website => c.websites.push(lv),
                PhoneKind::Phone => c.phones.push(lv),
            }
        }
        for (sf, v) in p.unknown {
            c.extra_fields
                .push(LabeledValue::new(format!("{} (subfield {sf})", p.label), v));
        }
    }

    // --- addresses, dropping repeats of the main primary address
    for ((idx, _), parts) in addresses {
        let c = &mut contacts[idx];
        let a = parts.address;
        for (sf, v) in parts.unknown {
            c.extra_fields.push(LabeledValue::new(
                format!("Address: {} (subfield {sf})", a.label),
                v,
            ));
        }
        if a.is_empty() {
            continue;
        }
        if address_key(&a) == address_key(&c.address) {
            stats.duplicates_skipped += 1;
            continue;
        }
        c.addresses.push(a);
    }

    // --- call log
    for r in &raw.contacts {
        let Some(&idx) = id_key(&s(r, "contactid")).and_then(|k| by_key.get(&k)) else {
            stats.orphaned_rows += 1;
            continue;
        };
        contacts[idx].call_log.push(CallLogEntry {
            contact_by: s(r, "contactby"),
            scheduled: s(r, "scheduled"),
            completed: s(r, "completed"),
            contact_type: s(r, "contacttype"),
            duration: s(r, "duration"),
            flags: int(r, "contactflags"),
            notes: s(r, "contactnotes"),
        });
    }

    // --- stats
    for c in &contacts {
        stats.phones += c.phones.len();
        stats.emails += c.emails.len();
        stats.addresses += c.addresses.len();
        stats.dates += c.dates.len();
        stats.websites += c.websites.len();
        stats.extra_fields += c.extra_fields.len();
        stats.call_log_entries += c.call_log.len();
        let scan = scanner::scan_contact(c);
        if scan.flagged {
            stats.flagged_notes += 1;
            stats.suggested_logins += scan.suggestions.len();
        }
    }
    stats.contacts = contacts.len();
    stats.categories = categories_seen.len();

    let meta = VaultMeta {
        name: source_name.to_string(),
        description: s(&status, "description"),
        custom_labels,
        source: format!("METZ Phones Pro import ({signature} v{version})"),
        ..Default::default()
    };
    Ok(ImportResult {
        meta,
        contacts,
        stats,
    })
}

/// Write an import into a vault (sets name/custom labels, bulk-inserts contacts).
pub fn import_into_vault(
    vault: &mut Vault,
    result: ImportResult,
    vault_name: Option<&str>,
) -> Result<ImportStats, ImportError> {
    let mut meta = result.meta.clone();
    if let Some(n) = vault_name {
        meta.name = n.to_string();
    }
    vault.set_meta(meta)?;
    vault.upsert_many(result.contacts)?;
    Ok(result.stats)
}

/// Structural, non-sensitive overview used by `rcontact-import --inspect`:
/// row counts per table and (fieldgroup, subfield) usage counts.
pub fn inspect(raw: &RawTables) -> String {
    let mut out = String::new();
    for (name, rows) in [
        ("main", &raw.main),
        ("metatable", &raw.metatable),
        ("metavalues", &raw.metavalues),
        ("contacts", &raw.contacts),
        ("status", &raw.status),
    ] {
        out.push_str(&format!("{name:<11} {:>6} rows\n", rows.len()));
    }
    let mut groups: BTreeMap<i64, usize> = BTreeMap::new();
    for r in &raw.metatable {
        *groups.entry(int(r, "metagroup")).or_default() += 1;
    }
    out.push_str("metatable definitions per metagroup:\n");
    for (g, n) in groups {
        out.push_str(&format!("  metagroup {g:<5} {n:>4} labels\n"));
    }
    let mut pairs: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for r in &raw.metavalues {
        *pairs
            .entry((int(r, "fieldgroup"), int(r, "subfield")))
            .or_default() += 1;
    }
    out.push_str("metavalues per (fieldgroup, subfield):\n");
    for ((g, sf), n) in pairs {
        out.push_str(&format!(
            "  fieldgroup {g:<5} subfield {sf:<3} {n:>6} values\n"
        ));
    }
    out
}
