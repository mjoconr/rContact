//! Linked shared vaults.
//!
//! A vault can *link* another vault on the same device. The linked vault's
//! data key is wrapped with the main vault's data key and stored as an
//! encrypted `vault_link` record, so it syncs with the main vault and never
//! sits in plaintext on disk. Unlocking the main vault unwraps those keys and
//! opens every linked vault that is present. Contacts from unlocked linked
//! vaults appear in one combined list; edits write straight back to the vault
//! the contact lives in.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{link_record_id, Contact, VaultLink};
use crate::search::{self, ContactSummary};
use crate::vault::Vault;
use crate::{Error, Result};

/// Why a linked vault could not be opened on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkProblem {
    /// The vault file is not on this device yet.
    MissingFile,
    /// The wrapped key no longer opens the vault (rotated key, damaged wrap).
    UnlockFailed,
}

/// A non-fatal problem with one linked vault. The main vault still opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkNotice {
    pub target_vault_id: String,
    pub display_name: String,
    pub problem: LinkProblem,
    pub message: String,
}

/// Map of vault id → file path for vaults present on this device.
pub type VaultFiles = HashMap<String, PathBuf>;

/// Combined A–Z / text search across the main vault and every unlocked linked vault.
pub fn combined_search(
    main: &Vault,
    linked: &HashMap<String, Vault>,
    query: &str,
    letter: Option<&str>,
) -> Vec<ContactSummary> {
    let mut hits: Vec<ContactSummary> = main
        .search(query, letter)
        .into_iter()
        .map(|s| search::tag_summary(s, main.vault_id(), main.meta().name.as_str(), false))
        .collect();
    for v in linked.values() {
        let name = v.meta().name.clone();
        hits.extend(
            v.search(query, letter)
                .into_iter()
                .map(|s| search::tag_summary(s, v.vault_id(), &name, true)),
        );
    }
    search::merge_sorted(hits)
}

/// Combined Recently Deleted list, most recently deleted first.
pub fn combined_trashed(
    main: &Vault,
    linked: &HashMap<String, Vault>,
) -> Result<Vec<ContactSummary>> {
    let mut out: Vec<ContactSummary> = main
        .list_trashed()?
        .into_iter()
        .map(|s| search::tag_summary(s, main.vault_id(), main.meta().name.as_str(), false))
        .collect();
    for v in linked.values() {
        let name = v.meta().name.clone();
        out.extend(
            v.list_trashed()?
                .into_iter()
                .map(|s| search::tag_summary(s, v.vault_id(), &name, true)),
        );
    }
    out.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
            .then_with(|| a.vault_id.cmp(&b.vault_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Active contact count across the main vault and unlocked linked vaults.
pub fn combined_contact_count(main: &Vault, linked: &HashMap<String, Vault>) -> usize {
    main.contact_count() + linked.values().map(Vault::contact_count).sum::<usize>()
}

/// Trash count across the main vault and unlocked linked vaults.
pub fn combined_trash_count(main: &Vault, linked: &HashMap<String, Vault>) -> usize {
    main.trash_count() + linked.values().map(Vault::trash_count).sum::<usize>()
}

/// Stamp the owning vault id onto a contact returned to the UI.
pub fn stamp_contact(mut c: Contact, vault_id: &str) -> Contact {
    c.vault_id = vault_id.to_string();
    c
}

/// Open every linked vault whose file is in `files`, using the wrapped keys
/// stored in `main`. Failures become notices; they never stop the main vault.
pub fn unlock_linked(
    main: &Vault,
    files: &VaultFiles,
) -> (HashMap<String, Vault>, Vec<LinkNotice>) {
    let mut opened = HashMap::new();
    let mut notices = Vec::new();
    for link in main.links() {
        match try_unlock_one(main, &link, files) {
            Ok(v) => {
                opened.insert(v.vault_id().to_string(), v);
            }
            Err(notice) => notices.push(notice),
        }
    }
    (opened, notices)
}

fn try_unlock_one(
    main: &Vault,
    link: &VaultLink,
    files: &VaultFiles,
) -> std::result::Result<Vault, LinkNotice> {
    let notice = |problem: LinkProblem, message: String| LinkNotice {
        target_vault_id: link.target_vault_id.clone(),
        display_name: link.display_name.clone(),
        problem,
        message,
    };
    let Some(path) = files.get(&link.target_vault_id) else {
        return Err(notice(
            LinkProblem::MissingFile,
            format!(
                "\"{}\" is linked but its vault file is not on this device yet. Add the vault, then unlock again — or unlink it.",
                link.display_name
            ),
        ));
    };
    if !path.exists() {
        return Err(notice(
            LinkProblem::MissingFile,
            format!(
                "\"{}\" is linked but its vault file is missing on this device. Add the vault, then unlock again — or unlink it.",
                link.display_name
            ),
        ));
    }
    let key = main.unwrap_linked_key(link).map_err(|_| {
        notice(
            LinkProblem::UnlockFailed,
            format!(
                "\"{}\" could not be unlocked with the saved key. Enter its master password to link it again, or unlink it.",
                link.display_name
            ),
        )
    })?;
    Vault::open_with_key(path, &key).map_err(|_| {
        notice(
            LinkProblem::UnlockFailed,
            format!(
                "\"{}\" could not be unlocked. Its password or key may have changed. Enter the master password to link it again, or unlink it.",
                link.display_name
            ),
        )
    })
}

/// Link `target_path` into `main`. The password must open the target vault.
/// Returns the opened target so the caller can keep it in the session.
pub fn link_vault(
    main: &mut Vault,
    target_path: &Path,
    password: &str,
    files: &VaultFiles,
) -> Result<Vault> {
    let target = Vault::open(target_path, password)?;
    if main.link(target.vault_id()).is_some() {
        return Err(Error::Invalid("that vault is already linked".into()));
    }
    finish_link(main, target, files)
}

/// Re-wrap a linked vault after the user re-enters its master password.
pub fn relink_vault(
    main: &mut Vault,
    target_path: &Path,
    password: &str,
    files: &VaultFiles,
) -> Result<Vault> {
    let target = Vault::open(target_path, password)?;
    if main.link(target.vault_id()).is_none() {
        return Err(Error::Invalid("that vault is not linked".into()));
    }
    finish_link(main, target, files)
}

fn finish_link(main: &mut Vault, target: Vault, files: &VaultFiles) -> Result<Vault> {
    if target.vault_id() == main.vault_id() {
        return Err(Error::Invalid("a vault cannot be linked to itself".into()));
    }
    if would_create_cycle(main, &target, files)? {
        return Err(Error::Invalid(
            "linking that vault would create a loop of linked vaults".into(),
        ));
    }
    let dek = target.export_data_key();
    let wrapped = main.wrap_linked_key(target.vault_id(), &dek)?;
    let display_name = if target.meta().name.trim().is_empty() {
        "Linked vault".into()
    } else {
        target.meta().name.clone()
    };
    main.put_link(VaultLink {
        target_vault_id: target.vault_id().to_string(),
        display_name,
        wrapped_key: wrapped,
        linked_at: 0,
        updated_at: 0,
        device_id: String::new(),
    })?;
    Ok(target)
}

/// `true` if linking `target` into `main` would create a cycle: `target` is
/// `main`, or following links from `target` (as far as files and wrapped keys
/// on this device allow) reaches `main`.
pub fn would_create_cycle(main: &Vault, target: &Vault, files: &VaultFiles) -> Result<bool> {
    if target.vault_id() == main.vault_id() {
        return Ok(true);
    }
    let goal = main.vault_id().to_string();
    let mut stack = vec![target.vault_id().to_string()];
    let mut seen = HashSet::new();
    // Seed with the already-open target so we can read its links without
    // needing its password again.
    let mut opened: HashMap<String, Vec<VaultLink>> = HashMap::new();
    opened.insert(target.vault_id().to_string(), target.links());

    while let Some(id) = stack.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if id == goal {
            return Ok(true);
        }
        let links = if let Some(l) = opened.get(&id) {
            l.clone()
        } else if let Some(path) = files.get(&id) {
            // We can only walk further if this vault is already linked from
            // `main` (we have a wrapped key) or we opened it as `target`.
            if let Some(link) = main.link(&id) {
                match try_unlock_one(main, link, files) {
                    Ok(v) => {
                        let ls = v.links();
                        opened.insert(id.clone(), ls.clone());
                        ls
                    }
                    Err(_) => continue,
                }
            } else if path.exists() {
                // No key: cannot inspect this vault's links.
                continue;
            } else {
                continue;
            }
        } else {
            continue;
        };
        for l in links {
            if l.target_vault_id == goal {
                return Ok(true);
            }
            stack.push(l.target_vault_id.clone());
        }
    }
    Ok(false)
}

/// Find a contact in the main vault or an unlocked linked vault.
pub fn find_contact<'a>(
    main: &'a Vault,
    linked: &'a HashMap<String, Vault>,
    vault_id: Option<&str>,
    contact_id: &str,
) -> Option<(&'a Vault, &'a Contact)> {
    if let Some(vid) = vault_id.filter(|s| !s.is_empty()) {
        if vid == main.vault_id() {
            return main.get_contact(contact_id).map(|c| (main, c));
        }
        return linked
            .get(vid)
            .and_then(|v| v.get_contact(contact_id).map(|c| (v, c)));
    }
    if let Some(c) = main.get_contact(contact_id) {
        return Some((main, c));
    }
    for v in linked.values() {
        if let Some(c) = v.get_contact(contact_id) {
            return Some((v, c));
        }
    }
    None
}

/// Which vault owns `contact_id` when the UI did not send a vault id.
pub fn resolve_vault_id(
    main: &Vault,
    linked: &HashMap<String, Vault>,
    vault_id: Option<&str>,
    contact_id: &str,
) -> Result<String> {
    if let Some(vid) = vault_id.filter(|s| !s.is_empty()) {
        if vid == main.vault_id() || linked.contains_key(vid) {
            return Ok(vid.to_string());
        }
        return Err(Error::NotFound(vid.into()));
    }
    if contact_id.is_empty() {
        return Ok(main.vault_id().to_string());
    }
    let in_main = main.get_contact(contact_id).is_some();
    let linked_hits: Vec<&str> = linked
        .iter()
        .filter(|(_, v)| v.get_contact(contact_id).is_some())
        .map(|(id, _)| id.as_str())
        .collect();
    match (in_main, linked_hits.as_slice()) {
        (true, []) => Ok(main.vault_id().to_string()),
        (false, [one]) => Ok((*one).to_string()),
        (true, _) | (false, [_, _, ..]) => Err(Error::Invalid(
            "this contact id exists in more than one vault; the vault must be specified".into(),
        )),
        (false, []) => Err(Error::NotFound(contact_id.into())),
    }
}

/// Record id used on disk for a link (exposed for tests).
pub fn stored_link_record_id(target_vault_id: &str) -> String {
    link_record_id(target_vault_id)
}
