//! The vault list on this device.
//!
//! Every vault is its own encrypted file. Vaults created on this device live
//! in the app's vault folder (`<app data>/vaults/*.vault`), and the list is a
//! scan of that folder. A small list file (`<app data>/vaults.json`, no secrets
//! in it) adds what a folder scan can't know:
//!
//! * which vault was opened last, so the lock screen selects it next time;
//! * a display name per vault: the vault's own name, saved when it is
//!   unlocked here, or a name set on this device only;
//! * vault files opened from elsewhere on a computer ("Open Existing Vault…");
//! * vaults removed from the list (the file itself is never deleted).
//!
//! Upgrading needs no manual step: the existing vaults are found by the
//! folder scan, and the last-opened vault remembered by earlier versions (in
//! the web view's storage) is adopted once ([`adopt_legacy_last`]). Quick Unlock
//! and sync settings are keyed by vault id or stored inside each vault, so
//! they keep working unchanged.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{path_key, plain_path_string};

/// File name of the list inside the app data folder.
pub const REGISTRY_FILE: &str = "vaults.json";
const CURRENT_VERSION: u32 = 1;

/// What this device remembers about its vaults. Keys are canonical file paths.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Registry {
    pub version: u32,
    /// The vault opened most recently (canonical path).
    pub last_path: Option<String>,
    /// The last-opened vault from an earlier version was already adopted.
    pub legacy_adopted: bool,
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub vault_id: Option<String>,
    /// The vault's own name, saved the last time it was unlocked here.
    pub name: Option<String>,
    /// Display name set on this device (wins over `name`).
    pub label: Option<String>,
    /// Unix time in milliseconds of the last unlock on this device.
    pub last_opened: Option<i64>,
    /// Lives outside the vault folder (added with "Open Existing Vault…").
    pub external: bool,
    /// Removed from the list (vault-folder files only; the file stays).
    pub hidden: bool,
    /// Joined as a shared-vault member: hide the file path in the UI.
    #[serde(default)]
    pub member: bool,
}

/// One row of the vault list.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct KnownVault {
    pub path: String,
    pub file_name: String,
    pub label: String,
    pub vault_id: Option<String>,
    pub last_opened: Option<i64>,
    pub external: bool,
    pub hidden: bool,
    /// True for member-role shared vaults: the UI must not show the file path.
    pub hide_path: bool,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_vault_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()) == Some("vault") && p.is_file()
}

/// Canonical form of a path as a list key (falls back to the path as given),
/// spelled without the Windows verbatim prefix like every other path in the app.
pub fn key(p: &Path) -> String {
    plain_path_string(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf()))
}

fn same(a: &str, b: &str) -> bool {
    path_key(a) == path_key(b)
}

fn stem_label(p: &Path) -> String {
    p.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .replace('_', " ")
}

/// Read the list; a missing or unreadable file gives an empty one.
pub fn load(app_data: &Path) -> Registry {
    std::fs::read(app_data.join(REGISTRY_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Write the list atomically (temp file + rename), readable by this user only.
pub fn save(app_data: &Path, reg: &Registry) -> std::io::Result<()> {
    std::fs::create_dir_all(app_data)?;
    let tmp = app_data.join(format!("{REGISTRY_FILE}.tmp"));
    let json = serde_json::to_vec_pretty(reg).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, app_data.join(REGISTRY_FILE))
}

/// Vault files directly inside the vault folder (canonical paths).
fn folder_vaults(vault_dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(vault_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| is_vault_file(p))
                .map(|p| PathBuf::from(key(&p)))
                .collect()
        })
        .unwrap_or_default()
}

/// First run of a version with this list (no list file yet): start on the
/// vault that was used most recently (newest file), until the remembered
/// vault from the earlier version is adopted. Returns `true` when the list
/// changed and should be saved.
pub fn migrate(reg: &mut Registry, vault_dir: &Path) -> bool {
    if reg.version >= CURRENT_VERSION {
        return false;
    }
    reg.version = CURRENT_VERSION;
    if reg.last_path.is_none() {
        reg.last_path = folder_vaults(vault_dir)
            .into_iter()
            .max_by_key(|p| {
                std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH)
            })
            .map(|p| p.display().to_string());
    }
    true
}

/// The entry for `path`, matching other spellings of the same path too.
fn entry<'a>(reg: &'a Registry, path: &str) -> Option<&'a Entry> {
    reg.entries.get(path).or_else(|| {
        reg.entries
            .iter()
            .find(|(k, _)| same(k, path))
            .map(|(_, e)| e)
    })
}

/// The key under which `path` is stored (an existing spelling, else `path`).
fn entry_key(reg: &Registry, path: &str) -> String {
    reg.entries
        .keys()
        .find(|k| same(k, path))
        .cloned()
        .unwrap_or_else(|| path.to_string())
}

/// Every known vault: the vault folder plus external files that still exist.
/// Removed ones are included only when `include_hidden`. Sorted by name.
pub fn list(reg: &Registry, vault_dir: &Path, include_hidden: bool) -> Vec<KnownVault> {
    let mut paths: Vec<(PathBuf, bool)> = folder_vaults(vault_dir)
        .into_iter()
        .map(|p| (p, false))
        .collect();
    for (k, e) in &reg.entries {
        let p = PathBuf::from(k);
        if e.external
            && is_vault_file(&p)
            && !paths.iter().any(|(q, _)| same(&q.display().to_string(), k))
        {
            paths.push((p, true));
        }
    }
    let mut out: Vec<KnownVault> = paths
        .into_iter()
        .filter_map(|(p, external)| {
            let k = p.display().to_string();
            let e = entry(reg, &k).cloned().unwrap_or_default();
            if e.hidden && !include_hidden {
                return None;
            }
            let label = e
                .label
                .clone()
                .or(e.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| stem_label(&p));
            Some(KnownVault {
                file_name: p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string(),
                path: k,
                label,
                vault_id: e.vault_id,
                last_opened: e.last_opened,
                external,
                hidden: e.hidden,
                hide_path: e.member,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    out
}

/// Which vault to offer first: the last opened one if it is still listed,
/// else the most recently opened, else the first. Removed vaults never.
pub fn preferred(reg: &Registry, vaults: &[KnownVault]) -> Option<String> {
    let visible: Vec<&KnownVault> = vaults.iter().filter(|v| !v.hidden).collect();
    if let Some(last) = &reg.last_path {
        if let Some(v) = visible.iter().find(|v| same(&v.path, last)) {
            return Some(v.path.clone());
        }
    }
    visible
        .iter()
        .filter(|v| v.last_opened.is_some())
        .max_by_key(|v| v.last_opened)
        .or(visible.first())
        .map(|v| v.path.clone())
}

/// One-time hand-over of the last-opened vault remembered by an earlier
/// version (id first, then path). Only used while no vault has been opened
/// with this version yet. Returns `true` when the list changed.
pub fn adopt_legacy_last(
    reg: &mut Registry,
    vaults: &[KnownVault],
    path: &str,
    vault_id: Option<&str>,
) -> bool {
    if reg.legacy_adopted {
        return false;
    }
    reg.legacy_adopted = true;
    let opened_here = reg.entries.values().any(|e| e.last_opened.is_some());
    if !opened_here {
        let visible = || vaults.iter().filter(|v| !v.hidden);
        let by_id = vault_id
            .filter(|id| !id.is_empty())
            .and_then(|id| visible().find(|v| v.vault_id.as_deref() == Some(id)));
        if let Some(v) = by_id.or_else(|| visible().find(|v| same(&v.path, path))) {
            reg.last_path = Some(v.path.clone());
        }
    }
    true
}

/// A vault was unlocked: remember it as the last one and save its id and name.
pub fn record_opened(reg: &mut Registry, path: &str, vault_id: &str, name: &str, at: i64) {
    let k = entry_key(reg, path);
    let e = reg.entries.entry(k.clone()).or_default();
    e.vault_id = Some(vault_id.to_string());
    if !name.trim().is_empty() {
        e.name = Some(name.to_string());
    }
    e.last_opened = Some(at);
    e.hidden = false;
    reg.last_path = Some(k);
}

/// Is `path` (canonical) directly inside the vault folder?
pub fn in_folder(vault_dir: &Path, path: &Path) -> bool {
    let dir = key(vault_dir);
    path.parent()
        .is_some_and(|p| same(&p.display().to_string(), &dir))
}

/// May the app open `path` (canonical)? Vault-folder files, or files the user
/// added with "Open Existing Vault…".
pub fn allowed(reg: &Registry, vault_dir: &Path, path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) != Some("vault") {
        return false;
    }
    in_folder(vault_dir, path)
        || entry(reg, &path.display().to_string()).is_some_and(|e| e.external)
}

/// Add a vault file chosen by the user (canonical path). A file inside the
/// vault folder is simply shown again.
pub fn add_existing(reg: &mut Registry, vault_dir: &Path, path: &Path, vault_id: &str) {
    let external = !in_folder(vault_dir, path);
    let k = entry_key(reg, &path.display().to_string());
    let e = reg.entries.entry(k).or_default();
    e.hidden = false;
    e.external = external;
    e.vault_id = Some(vault_id.to_string());
}

/// Set (or with an empty label, clear) the name shown on this device.
pub fn set_label(reg: &mut Registry, path: &str, label: &str) {
    let k = entry_key(reg, path);
    let e = reg.entries.entry(k).or_default();
    let t = label.trim();
    e.label = (!t.is_empty()).then(|| t.to_string());
}

/// The open vault was renamed inside the vault: save it and drop any local name.
pub fn set_name(reg: &mut Registry, path: &str, name: &str) {
    let k = entry_key(reg, path);
    let e = reg.entries.entry(k).or_default();
    e.name = Some(name.to_string());
    e.label = None;
}

/// Remove a vault from the list. The file is never touched: an external file
/// is forgotten, a vault-folder file is hidden (and can be shown again).
pub fn remove(reg: &mut Registry, vault_dir: &Path, path: &str) {
    let k = entry_key(reg, path);
    if in_folder(vault_dir, Path::new(path)) {
        reg.entries.entry(k.clone()).or_default().hidden = true;
    } else {
        reg.entries.remove(&k);
    }
    if reg.last_path.as_deref().is_some_and(|l| same(l, path)) {
        reg.last_path = None;
    }
}

/// A vault file was deleted from this device: forget it completely and, if it was
/// the last opened one, fall back to the most recently opened remaining vault.
pub fn forget_deleted(reg: &mut Registry, path: &str) {
    let k = entry_key(reg, path);
    reg.entries.remove(&k);
    if reg.last_path.as_deref().is_some_and(|l| same(l, path)) {
        reg.last_path = reg
            .entries
            .iter()
            .filter(|(k, e)| !e.hidden && Path::new(k.as_str()).is_file())
            .filter_map(|(k, e)| e.last_opened.map(|t| (t, k.clone())))
            .max()
            .map(|(_, k)| k);
    }
}

/// Show a removed vault-folder vault again.
pub fn restore(reg: &mut Registry, path: &str) {
    let k = entry_key(reg, path);
    if let Some(e) = reg.entries.get_mut(&k) {
        e.hidden = false;
    }
}

/// Remember whether this vault is a shared-vault member (hides its file path).
pub fn set_member(reg: &mut Registry, path: &str, member: bool) {
    let k = entry_key(reg, path);
    reg.entries.entry(k).or_default().member = member;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _tmp: tempfile::TempDir,
        data: PathBuf,
        dir: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let data = PathBuf::from(key(tmp.path()));
        let dir = data.join("vaults");
        std::fs::create_dir_all(&dir).unwrap();
        Fixture {
            _tmp: tmp,
            data,
            dir,
        }
    }

    fn touch(p: &Path) -> String {
        std::fs::write(p, b"x").unwrap();
        key(p)
    }

    #[test]
    fn lists_the_folder_with_file_names_until_a_vault_is_opened() {
        let f = fixture();
        let a = touch(&f.dir.join("Home_Phones.vault"));
        touch(&f.dir.join("notes.txt"));
        let mut r = Registry::default();
        let l = list(&r, &f.dir, false);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].label, "Home Phones");
        record_opened(&mut r, &a, "id-a", "Family", 5);
        let l = list(&r, &f.dir, false);
        assert_eq!(l[0].label, "Family");
        assert_eq!(l[0].vault_id.as_deref(), Some("id-a"));
        assert_eq!(l[0].last_opened, Some(5));
        assert_eq!(r.last_path.as_deref(), Some(a.as_str()));
    }

    #[test]
    fn local_name_wins_and_a_real_rename_clears_it() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "Alpha", 1);
        set_label(&mut r, &a, "  Shared office  ");
        assert_eq!(list(&r, &f.dir, false)[0].label, "Shared office");
        set_name(&mut r, &a, "Beta");
        assert_eq!(list(&r, &f.dir, false)[0].label, "Beta");
        set_label(&mut r, &a, "Local");
        set_label(&mut r, &a, "   ");
        assert_eq!(list(&r, &f.dir, false)[0].label, "Beta");
    }

    #[test]
    fn removing_hides_folder_vaults_and_show_again_restores_them() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let b = touch(&f.dir.join("b.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "A", 1);
        record_opened(&mut r, &b, "id-b", "B", 2);
        remove(&mut r, &f.dir, &b);
        assert!(Path::new(&b).is_file(), "the file is never deleted");
        assert_eq!(list(&r, &f.dir, false).len(), 1);
        let all = list(&r, &f.dir, true);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|v| v.path == b && v.hidden));
        // A removed vault is never the default.
        assert_eq!(r.last_path, None);
        assert_eq!(preferred(&r, &all).as_deref(), Some(a.as_str()));
        restore(&mut r, &b);
        assert_eq!(list(&r, &f.dir, false).len(), 2);
    }

    #[test]
    fn removed_vault_is_skipped_even_if_it_was_opened_most_recently() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let b = touch(&f.dir.join("b.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "A", 1);
        record_opened(&mut r, &b, "id-b", "B", 9);
        r.entries.get_mut(&b).unwrap().hidden = true;
        let all = list(&r, &f.dir, true);
        assert_eq!(preferred(&r, &all).as_deref(), Some(a.as_str()));
    }

    #[test]
    fn external_vaults_are_added_allowed_and_forgotten() {
        let f = fixture();
        let outside = f.data.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        let x = touch(&outside.join("x.vault"));
        let mut r = Registry::default();
        assert!(!allowed(&r, &f.dir, Path::new(&x)));
        add_existing(&mut r, &f.dir, Path::new(&x), "id-x");
        assert!(allowed(&r, &f.dir, Path::new(&x)));
        let l = list(&r, &f.dir, false);
        assert_eq!(l.len(), 1);
        assert!(l[0].external);
        remove(&mut r, &f.dir, &x);
        assert!(!allowed(&r, &f.dir, Path::new(&x)));
        assert!(list(&r, &f.dir, true).is_empty());
        assert!(Path::new(&x).is_file(), "the file is never deleted");
    }

    #[test]
    fn adding_a_folder_vault_just_shows_it_again() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let mut r = Registry::default();
        remove(&mut r, &f.dir, &a);
        add_existing(&mut r, &f.dir, Path::new(&a), "id-a");
        let l = list(&r, &f.dir, false);
        assert_eq!(l.len(), 1);
        assert!(!l[0].external);
    }

    #[test]
    fn only_vault_files_in_the_folder_or_added_are_allowed() {
        let f = fixture();
        let txt = touch(&f.dir.join("a.txt"));
        let mut r = Registry::default();
        assert!(!allowed(&r, &f.dir, Path::new(&txt)));
        r.entries.insert(
            txt.clone(),
            Entry {
                external: true,
                ..Default::default()
            },
        );
        assert!(!allowed(&r, &f.dir, Path::new(&txt)));
        let sub = f.dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let nested = touch(&sub.join("n.vault"));
        assert!(!allowed(&Registry::default(), &f.dir, Path::new(&nested)));
        let a = touch(&f.dir.join("a.vault"));
        assert!(allowed(&Registry::default(), &f.dir, Path::new(&a)));
    }

    #[test]
    fn deleting_falls_back_to_the_previously_opened_vault() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let b = touch(&f.dir.join("b.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "A", 10);
        record_opened(&mut r, &b, "id-b", "B", 20);
        std::fs::remove_file(&b).unwrap();
        forget_deleted(&mut r, &b);
        assert!(!r.entries.contains_key(&b));
        assert_eq!(r.last_path.as_deref(), Some(a.as_str()));
        std::fs::remove_file(&a).unwrap();
        forget_deleted(&mut r, &a);
        assert_eq!(r.last_path, None);
        assert!(list(&r, &f.dir, true).is_empty());
    }

    #[test]
    fn first_run_starts_on_the_newest_file() {
        let f = fixture();
        touch(&f.dir.join("old.vault"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        let new = touch(&f.dir.join("new.vault"));
        let mut r = Registry::default();
        assert!(migrate(&mut r, &f.dir));
        assert_eq!(r.last_path.as_deref(), Some(new.as_str()));
        assert!(!migrate(&mut r, &f.dir), "runs only once");
    }

    #[test]
    fn legacy_last_vault_is_adopted_once_by_id_then_path() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let b = touch(&f.dir.join("b.vault"));
        let mut r = Registry::default();
        migrate(&mut r, &f.dir);
        r.entries.insert(
            a.clone(),
            Entry {
                vault_id: Some("id-a".into()),
                ..Default::default()
            },
        );
        let all = list(&r, &f.dir, true);
        // The id wins even when the remembered path is stale.
        assert!(adopt_legacy_last(
            &mut r,
            &all,
            "/gone/old.vault",
            Some("id-a")
        ));
        assert_eq!(r.last_path.as_deref(), Some(a.as_str()));
        // Only once.
        assert!(!adopt_legacy_last(&mut r, &all, &b, None));
        assert_eq!(r.last_path.as_deref(), Some(a.as_str()));

        let mut r2 = Registry::default();
        let all2 = list(&r2, &f.dir, true);
        adopt_legacy_last(&mut r2, &all2, &b, None);
        assert_eq!(r2.last_path.as_deref(), Some(b.as_str()));
    }

    #[test]
    fn legacy_value_never_overrides_a_vault_opened_with_this_version() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let b = touch(&f.dir.join("b.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "A", 1);
        let all = list(&r, &f.dir, true);
        adopt_legacy_last(&mut r, &all, &b, None);
        assert_eq!(r.last_path.as_deref(), Some(a.as_str()));
    }

    #[test]
    fn legacy_value_pointing_at_a_removed_vault_is_ignored() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let mut r = Registry::default();
        remove(&mut r, &f.dir, &a);
        let all = list(&r, &f.dir, true);
        adopt_legacy_last(&mut r, &all, &a, None);
        assert_eq!(r.last_path, None);
    }

    #[test]
    fn saves_and_loads_the_list_without_secrets() {
        let f = fixture();
        let a = touch(&f.dir.join("a.vault"));
        let mut r = Registry::default();
        record_opened(&mut r, &a, "id-a", "A", 3);
        save(&f.data, &r).unwrap();
        assert_eq!(load(&f.data), r);
        let raw = std::fs::read_to_string(f.data.join(REGISTRY_FILE)).unwrap();
        assert!(!raw.contains("password"));
        // A damaged file reads as an empty list instead of failing.
        std::fs::write(f.data.join(REGISTRY_FILE), b"{not json").unwrap();
        assert_eq!(load(&f.data), Registry::default());
    }
}
