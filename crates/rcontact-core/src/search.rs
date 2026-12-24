//! In-memory A–Z filter + full-text search over decrypted contacts.
//!
//! The index lives only in RAM while the vault is unlocked. Credential
//! passwords are **never** indexed, and snippets are run through
//! [`crate::scanner::mask_secrets`] so passwords typed into notes never show
//! up in result lists.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::Contact;
use crate::scanner::scan_contact;

/// Row shown in the left-hand contact table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, zeroize::Zeroize)]
pub struct ContactSummary {
    pub id: String,
    pub row_num: Option<i64>,
    pub company: String,
    pub last_name: String,
    pub first_name: String,
    pub display_name: String,
    /// First letter used by the A–Z strip (`'#'` for digits/other).
    pub letter: String,
    pub phone: String,
    pub has_logins: bool,
    pub login_count: usize,
    /// Notes look like they contain passwords that are not yet saved as logins.
    pub flagged_notes: bool,
    pub is_conflict_copy: bool,
    /// Number of other vaults this contact is shared into ("Shared" badge).
    pub shared_count: usize,
    /// When the contact was moved to Recently Deleted (ms since epoch), if it was.
    pub deleted_at: Option<i64>,
    /// Short context for search matches (secrets masked).
    pub snippet: Option<String>,
    /// Vault this contact lives in (always set in a combined list).
    #[serde(default)]
    pub vault_id: String,
    /// Display name of a linked vault; empty for contacts in the open vault.
    #[serde(default)]
    pub vault_name: String,
    /// `true` when the contact lives in a linked vault, not the open one.
    #[serde(default)]
    pub linked: bool,
}

struct Entry {
    summary: ContactSummary,
    sort_key: String,
    /// (field label, lowercase text) – excludes passwords.
    fields: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub struct SearchIndex {
    entries: HashMap<String, Entry>,
}

impl Drop for SearchIndex {
    /// The index holds lower-cased copies of names, notes etc.; wipe them when
    /// the vault locks rather than leaving them in freed memory.
    fn drop(&mut self) {
        use zeroize::Zeroize;
        for e in self.entries.values_mut() {
            e.summary.zeroize();
            e.sort_key.zeroize();
            for (_, text) in &mut e.fields {
                text.zeroize();
            }
        }
    }
}

/// Letter bucket for the A–Z strip.
pub fn letter_of(sort_key: &str) -> String {
    match sort_key.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
        _ => "#".into(),
    }
}

fn indexed_fields(c: &Contact) -> Vec<(&'static str, String)> {
    let mut f: Vec<(&'static str, String)> = vec![
        (
            "Name",
            format!(
                "{} {} {} {} {}",
                c.prefix, c.first_name, c.middle_name, c.last_name, c.suffix
            ),
        ),
        ("Company", c.company.clone()),
        ("Title", format!("{} {}", c.title, c.department)),
        ("Address", c.address.one_line()),
        ("Phone", format!("{} {}", c.phone, c.fax)),
        ("Email", c.email.clone()),
        ("Note", c.note1.clone()),
        ("Note 2", c.note2.clone()),
        ("Custom", c.custom.join(" ")),
        ("Category", c.categories.join(" ")),
    ];
    for p in &c.phones {
        f.push(("Phone", format!("{} {}", p.label, p.value)));
    }
    for e in c.emails.iter().chain(c.websites.iter()) {
        f.push(("Email", e.value.clone()));
    }
    for a in &c.addresses {
        f.push(("Address", a.one_line()));
    }
    for x in c.dates.iter().chain(c.extra_fields.iter()) {
        f.push(("Field", format!("{} {}", x.label, x.value)));
    }
    for cr in &c.credentials {
        // label, url and username are searchable — the password is NOT.
        f.push(("Login", format!("{} {} {}", cr.label, cr.url, cr.username)));
    }
    f.into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k, v.to_lowercase()))
        .collect()
}

pub fn summarize(c: &Contact) -> ContactSummary {
    let sort_key = c.sort_key();
    let scan = scan_contact(c);
    ContactSummary {
        id: c.id.clone(),
        row_num: c.row_num,
        company: c.company.clone(),
        last_name: c.last_name.clone(),
        first_name: c.first_name.clone(),
        display_name: c.display_name(),
        letter: letter_of(&sort_key),
        phone: c.phone.clone(),
        has_logins: !c.credentials.is_empty(),
        login_count: c.credentials.len(),
        flagged_notes: scan.flagged,
        is_conflict_copy: c.conflict_of.is_some(),
        shared_count: c.shared_links.len(),
        deleted_at: c.deleted_at,
        snippet: None,
        vault_id: String::new(),
        vault_name: String::new(),
        linked: false,
    }
}

/// Sort key matching [`Contact::sort_key`]: company, else last name, else first.
pub fn summary_sort_key(s: &ContactSummary) -> String {
    for x in [&s.company, &s.last_name, &s.first_name] {
        let t = x.trim();
        if !t.is_empty() {
            return t.to_lowercase();
        }
    }
    String::new()
}

/// Merge already-filtered lists from several vaults and sort them together.
pub fn merge_sorted(mut hits: Vec<ContactSummary>) -> Vec<ContactSummary> {
    let ci = |s: &str| s.trim().to_lowercase();
    hits.sort_by(|a, b| {
        summary_sort_key(a)
            .cmp(&summary_sort_key(b))
            .then_with(|| ci(&a.last_name).cmp(&ci(&b.last_name)))
            .then_with(|| ci(&a.first_name).cmp(&ci(&b.first_name)))
            .then_with(|| a.vault_id.cmp(&b.vault_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    hits
}

/// Stamp vault identity onto a summary from one vault's search index.
pub fn tag_summary(
    mut s: ContactSummary,
    vault_id: &str,
    vault_name: &str,
    linked: bool,
) -> ContactSummary {
    s.vault_id = vault_id.to_string();
    s.vault_name = if linked {
        vault_name.to_string()
    } else {
        String::new()
    };
    s.linked = linked;
    s
}

fn snippet(field: &str, text_lower: &str, pos: usize, len: usize) -> String {
    // Mask secrets with one bullet per character so char positions stay aligned,
    // then cut the window from the masked text. A query that matched inside a
    // password therefore only ever shows bullets.
    let mut masked = text_lower.to_string();
    for f in crate::scanner::find_secrets(text_lower) {
        if matches!(
            f.kind,
            crate::scanner::FindingKind::Password | crate::scanner::FindingKind::Pin
        ) {
            let bullets = "•".repeat(f.value.chars().count());
            masked = masked.replace(&f.value, &bullets);
        }
    }
    let chars: Vec<char> = masked.chars().collect();
    let char_pos = text_lower[..pos].chars().count();
    let qlen = text_lower[pos..pos + len].chars().count();
    let start = char_pos.saturating_sub(24);
    let end = (char_pos + qlen + 24).min(chars.len());
    let s: String = chars[start..end]
        .iter()
        .collect::<String>()
        .replace(['\r', '\n'], " ");
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < chars.len() { "…" } else { "" };
    format!("{field}: {prefix}{}{suffix}", s.trim())
}

impl SearchIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, c: &Contact) {
        let summary = summarize(c);
        self.entries.insert(
            c.id.clone(),
            Entry {
                sort_key: c.sort_key(),
                fields: indexed_fields(c),
                summary,
            },
        );
    }

    pub fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Filter by letter (`None`/`"All"` = all, `"#"` = non-alphabetic) and
    /// by a free-text query (all whitespace-separated terms must match).
    pub fn search(&self, query: &str, letter: Option<&str>) -> Vec<ContactSummary> {
        let letter = letter
            .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("all"))
            .map(|l| l.to_uppercase());
        let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
        let mut hits: Vec<(&String, ContactSummary)> = Vec::new();
        'outer: for e in self.entries.values() {
            if let Some(l) = &letter {
                if &e.summary.letter != l {
                    continue;
                }
            }
            let mut snip = None;
            for t in &terms {
                let mut found = false;
                for (label, text) in &e.fields {
                    if let Some(pos) = text.find(t.as_str()) {
                        found = true;
                        if snip.is_none() && !matches!(*label, "Name" | "Company") {
                            snip = Some(snippet(label, text, pos, t.len()));
                        }
                        break;
                    }
                }
                if !found {
                    continue 'outer;
                }
            }
            let mut s = e.summary.clone();
            s.snippet = snip;
            hits.push((&e.sort_key, s));
        }
        // Company (or last name when there is no company), then last name, first name, id.
        let ci = |s: &str| s.trim().to_lowercase();
        hits.sort_by(|a, b| {
            a.0.cmp(b.0)
                .then_with(|| ci(&a.1.last_name).cmp(&ci(&b.1.last_name)))
                .then_with(|| ci(&a.1.first_name).cmp(&ci(&b.1.first_name)))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        hits.into_iter().map(|(_, s)| s).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CredentialEntry, LabeledValue};

    fn c(first: &str, last: &str, company: &str) -> Contact {
        let mut c = Contact::new();
        c.first_name = first.into();
        c.last_name = last.into();
        c.company = company.into();
        c
    }

    fn index() -> SearchIndex {
        let mut idx = SearchIndex::new();
        let mut a = c("Rowan", "Adams", "");
        a.note1 = "MyGov login: rowan77 password: Sup3rS3cret!".into();
        a.phones.push(LabeledValue::new("Mobile", "0412 555 111"));
        idx.upsert(&a);
        let mut b = c("", "", "Bunnings");
        b.credentials.push(CredentialEntry::new(
            "Bunnings online",
            "",
            "ron@example.com",
            "TopSecretPw9",
        ));
        idx.upsert(&b);
        idx.upsert(&c("Zed", "Zulu", "Acme"));
        idx.upsert(&c("", "", "3M Australia"));
        idx
    }

    #[test]
    fn az_filter() {
        let idx = index();
        assert_eq!(idx.search("", None).len(), 4);
        assert_eq!(idx.search("", Some("All")).len(), 4);
        // A holds Adams and Acme.
        let a = idx.search("", Some("a"));
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].company, "Acme");
        assert_eq!(a[1].last_name, "Adams");
        assert_eq!(idx.search("", Some("B"))[0].company, "Bunnings");
        assert_eq!(idx.search("", Some("#"))[0].company, "3M Australia");
        assert!(idx.search("", Some("Q")).is_empty());
        // sorted
        let all: Vec<_> = idx.search("", None).into_iter().map(|s| s.letter).collect();
        assert_eq!(all, vec!["#", "A", "A", "B"]);
    }

    #[test]
    fn sorted_by_company_ignoring_case() {
        let mut idx = SearchIndex::new();
        let add = |idx: &mut SearchIndex, first: &str, last: &str, company: &str| {
            let x = c(first, last, company);
            idx.upsert(&x);
            x.id
        };
        add(&mut idx, "Ann", "Young", "zeta Ltd");
        add(&mut idx, "Bob", "Adams", "Beta Co");
        add(&mut idx, "Cy", "Zane", "  alpha");
        add(&mut idx, "Di", "Baker", "ALPHA");
        add(&mut idx, "Ed", "Clark", "alpha");
        add(&mut idx, "Fay", "Green", ""); // no company: sorted by last name
        add(&mut idx, "Gus", "", ""); // neither: sorted by first name
        let all = idx.search("", None);
        let order: Vec<String> = all
            .iter()
            .map(|s| format!("{}|{}|{}", s.company.trim(), s.last_name, s.first_name))
            .collect();
        assert_eq!(
            order,
            vec![
                "ALPHA|Baker|Di",
                "alpha|Clark|Ed",
                "alpha|Zane|Cy",
                "Beta Co|Adams|Bob",
                "|Green|Fay",
                "||Gus",
                "zeta Ltd|Young|Ann",
            ]
        );
        // A-Z letters follow the same key.
        let letters: Vec<_> = all.iter().map(|s| s.letter.clone()).collect();
        assert_eq!(letters, vec!["A", "A", "A", "B", "G", "G", "Z"]);
    }

    #[test]
    fn full_text() {
        let idx = index();
        assert_eq!(idx.search("0412", None)[0].last_name, "Adams");
        assert_eq!(idx.search("rowan adams", None).len(), 1);
        assert_eq!(idx.search("bunnings ron@example", None).len(), 1);
        assert!(idx.search("nomatch", None).is_empty());
        // Letters follow the company: "Zed Zulu" of Acme is under A.
        assert_eq!(idx.search("zulu", Some("A")).len(), 1);
        assert!(idx.search("zulu", Some("Z")).is_empty());
    }

    #[test]
    fn passwords_never_searchable_or_leaked() {
        let idx = index();
        // credential password is not indexed at all
        assert!(idx.search("TopSecretPw9", None).is_empty());
        // a note match never reveals the password in the snippet
        let hits = idx.search("mygov", None);
        assert_eq!(hits.len(), 1);
        let snip = hits[0].snippet.clone().unwrap();
        assert!(!snip.to_lowercase().contains("sup3rs3cret"), "{snip}");
        assert!(hits[0].flagged_notes);
        for h in idx.search("sup3r", None) {
            let s = h.snippet.unwrap_or_default().to_lowercase();
            assert!(!s.contains("sup3r"), "{s}");
        }
        assert!(idx.search("", None).iter().any(|s| s.has_logins));
    }
}
