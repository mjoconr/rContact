//! Heuristic scanner that spots passwords / PINs / usernames typed into the
//! free-text Notes fields (a common habit in old phone books) and turns
//! them into one-click [`CredentialSuggestion`]s.
//!
//! The scanner never modifies data: the UI offers "Move into a Login" which
//! creates an encrypted [`CredentialEntry`] and leaves the original note as-is.

use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::model::{Contact, CredentialEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingKind {
    Password,
    Pin,
    Username,
    Url,
}

/// A single raw hit inside a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub value: String,
    pub line: usize,
    /// For usernames: came from an explicit "user"/"login" keyword (vs. "email"/"account").
    #[serde(default)]
    pub strict: bool,
}

/// A proposed login extracted from a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialSuggestion {
    /// `"note1"` or `"note2"`.
    pub source_field: String,
    pub label: String,
    pub url: String,
    pub username: String,
    pub password: String,
    /// True when `password` is a numeric PIN.
    pub is_pin: bool,
    pub confidence: Confidence,
    /// 0-based line numbers in the note that produced this suggestion.
    pub lines: Vec<usize>,
    /// Internal: username came from an explicit login keyword.
    #[serde(skip)]
    pub strict_user: bool,
}

impl CredentialSuggestion {
    /// Convert into a new credential entry (UI "one-click extract").
    pub fn to_credential(&self) -> CredentialEntry {
        let now = crate::now_ms();
        CredentialEntry {
            id: uuid::Uuid::new_v4().to_string(),
            label: self.label.clone(),
            url: self.url.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
            notes: if self.is_pin {
                "PIN".into()
            } else {
                String::new()
            },
            created_at: now,
            updated_at: now,
            source: self.source_field.clone(),
            totp_secret: String::new(),
            password_history: Vec::new(),
        }
    }
}

/// Result of scanning one contact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteScan {
    pub flagged: bool,
    pub suggestions: Vec<CredentialSuggestion>,
}

const PASSWORD_KW: &str = r"pass\s*words?|passwd|pword|pwd|p/w|pw|pass|passcode|pass\s*code|secret|security\s*code|access\s*code";
const PIN_KW: &str = r"pin(?:\s*(?:no\.?|number|#|code))?";
const USER_KW: &str =
    r"user\s*names?|user\s*id|userid|user|login(?:\s*(?:id|name))?|log\s*in|logon|uid";
const ACCOUNT_KW: &str = r"acct(?:\s*(?:no\.?|#))?|account(?:\s*(?:no\.?|number|#|id))?|member(?:ship)?\s*(?:no\.?|number|#|id)|customer\s*(?:no\.?|number|id)|client\s*(?:no\.?|number|id)|crn|e-?mail";

// The patterns below are compile-time constants exercised by every scanner
// test, so `Regex::new` cannot fail at runtime; `expect` documents that
// invariant (the idiom recommended by the `regex` crate docs).
const STATIC_RE: &str = "built-in scanner regex is valid";

#[allow(clippy::expect_used)]
fn kw_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r"(?i)(?:^|[\s,;(\[/|])(?:(?P<pin>{PIN_KW})|(?P<pw>{PASSWORD_KW})|(?P<user>{USER_KW})|(?P<acct>{ACCOUNT_KW}))\s*(?:[:=#>]+|-+\s|\bis\b|\s-\s)\s*(?P<val>[^\s,;]+)"
        ))
        .expect(STATIC_RE)
    })
}

#[allow(clippy::expect_used)]
fn pin_bare_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:^|\s)pin\s+(?P<val>\d{4,8})\b").expect(STATIC_RE))
}

#[allow(clippy::expect_used)]
fn kw_only_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r"(?i)^\s*(?:(?P<pin>{PIN_KW})|(?P<pw>{PASSWORD_KW})|(?P<user>{USER_KW})|(?P<acct>{ACCOUNT_KW}))\s*[:=#-]?\s*$"
        ))
        .expect(STATIC_RE)
    })
}

#[allow(clippy::expect_used)]
fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:https?://[^\s,;]+|www\.[a-z0-9.-]+\.[a-z]{2,}[^\s,;]*|[a-z0-9-]+\.(?:com|net|org|gov|edu|io)(?:\.au)?(?:/[^\s,;]*)?)").expect(STATIC_RE)
    })
}

fn clean_value(v: &str) -> String {
    v.trim_end_matches(['.', ')', ']']).trim().to_string()
}

fn looks_like_strong_token(tok: &str) -> bool {
    let len = tok.chars().count();
    if !(8..=40).contains(&len) || tok.contains('@') || url_regex().is_match(tok) {
        return false;
    }
    let lower = tok.chars().any(|c| c.is_ascii_lowercase());
    let upper = tok.chars().any(|c| c.is_ascii_uppercase());
    let digit = tok.chars().any(|c| c.is_ascii_digit());
    let symbol = tok.chars().any(|c| "!@#$%^&*?_+=~".contains(c));
    lower && digit && (upper || symbol)
}

/// Find raw hits in one note.
pub fn find_secrets(note: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let lines: Vec<&str> = note.lines().collect();
    let mut skip_next = false;
    for (i, line) in lines.iter().enumerate() {
        if skip_next {
            skip_next = false;
            // value line consumed by previous "Password:" style line
            continue;
        }
        let mut line_hits = 0;
        for cap in kw_regex().captures_iter(line) {
            let kind = if cap.name("pin").is_some() {
                FindingKind::Pin
            } else if cap.name("pw").is_some() {
                FindingKind::Password
            } else {
                FindingKind::Username
            };
            let value = clean_value(&cap["val"]);
            if value.is_empty() {
                continue;
            }
            // PIN must be mostly digits, otherwise treat as a password.
            let kind = if kind == FindingKind::Pin && !value.chars().all(|c| c.is_ascii_digit()) {
                FindingKind::Password
            } else {
                kind
            };
            let strict = cap.name("user").is_some();
            out.push(Finding {
                kind,
                value,
                line: i,
                strict,
            });
            line_hits += 1;
        }
        for cap in pin_bare_regex().captures_iter(line) {
            out.push(Finding {
                kind: FindingKind::Pin,
                value: cap["val"].to_string(),
                line: i,
                strict: false,
            });
            line_hits += 1;
        }
        if line_hits == 0 {
            if let Some(cap) = kw_only_line_regex().captures(line) {
                // "Password" on its own line → value is the next non-empty line's first token
                if let Some(next) = lines.get(i + 1) {
                    if let Some(tok) = next.split_whitespace().next() {
                        let kind = if cap.name("pin").is_some()
                            && tok.chars().all(|c| c.is_ascii_digit())
                        {
                            FindingKind::Pin
                        } else if cap.name("user").is_some() || cap.name("acct").is_some() {
                            FindingKind::Username
                        } else {
                            FindingKind::Password
                        };
                        out.push(Finding {
                            kind,
                            value: clean_value(tok),
                            line: i + 1,
                            strict: cap.name("user").is_some(),
                        });
                        skip_next = true;
                        line_hits += 1;
                    }
                }
            }
        }
        for m in url_regex().find_iter(line) {
            // ignore e-mail domains
            let before = &line[..m.start()];
            if before.ends_with('@') {
                continue;
            }
            out.push(Finding {
                kind: FindingKind::Url,
                value: clean_value(m.as_str()),
                line: i,
                strict: false,
            });
        }
        if line_hits == 0 {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.len() == 1 && looks_like_strong_token(toks[0]) {
                out.push(Finding {
                    kind: FindingKind::Password,
                    value: toks[0].to_string(),
                    line: i,
                    strict: false,
                });
            }
        }
    }
    out
}

fn label_from_url(url: &str) -> String {
    let s = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    s.split('/').next().unwrap_or(s).to_string()
}

/// Lines like "Westpac" / "Bank:" just before a credential make good labels.
fn heading_label(lines: &[&str], line: usize) -> Option<String> {
    let cur = lines.get(line)?;
    // Text before the first keyword on the same line, e.g. "NAB  user: x pass: y"
    if let Some(m) = kw_regex().find(cur) {
        let pre = cur[..m.start()]
            .trim()
            .trim_end_matches([':', '-', ','])
            .trim();
        if !pre.is_empty() && pre.len() <= 40 && kw_regex().find(pre).is_none() {
            return Some(pre.to_string());
        }
    }
    if line == 0 {
        return None;
    }
    let prev = lines[line - 1].trim().trim_end_matches(':').trim();
    if prev.is_empty()
        || prev.len() > 40
        || kw_regex().is_match(prev)
        || kw_only_line_regex().is_match(prev)
        || url_regex().is_match(prev)
    {
        return None;
    }
    Some(prev.to_string())
}

/// Scan a single note into suggestions.
pub fn scan_note(note: &str, source_field: &str, default_label: &str) -> Vec<CredentialSuggestion> {
    let findings = find_secrets(note);
    let lines: Vec<&str> = note.lines().collect();
    let mut out: Vec<CredentialSuggestion> = Vec::new();
    let mut cur: Option<CredentialSuggestion> = None;
    let mut pending_url = String::new();

    let new_sugg = |line: usize| CredentialSuggestion {
        source_field: source_field.to_string(),
        label: heading_label(&lines, line).unwrap_or_default(),
        url: String::new(),
        username: String::new(),
        password: String::new(),
        is_pin: false,
        confidence: Confidence::Low,
        lines: vec![],
        strict_user: false,
    };

    let flush = |s: Option<CredentialSuggestion>, out: &mut Vec<CredentialSuggestion>| {
        if let Some(s) = s {
            // Username-only hits count only for explicit "user:"/"login:" keywords
            // (a lone "email: x" in a note is normal contact info).
            if !s.password.is_empty() || (s.strict_user && !s.username.is_empty()) {
                out.push(s);
            }
        }
    };

    for f in &findings {
        match f.kind {
            FindingKind::Url => {
                match cur.as_mut() {
                    Some(c)
                        if c.url.is_empty() && c.lines.last().is_some_and(|l| f.line <= l + 1) =>
                    {
                        c.url = f.value.clone()
                    }
                    _ => pending_url = f.value.clone(),
                }
                continue;
            }
            FindingKind::Username => {
                if cur
                    .as_ref()
                    .is_some_and(|c| !c.username.is_empty() || !c.password.is_empty())
                {
                    flush(cur.take(), &mut out);
                }
            }
            FindingKind::Password | FindingKind::Pin => {
                if cur.as_ref().is_some_and(|c| {
                    !c.password.is_empty() || c.lines.last().is_some_and(|l| f.line > l + 2)
                }) {
                    flush(cur.take(), &mut out);
                }
            }
        }
        let c = cur.get_or_insert_with(|| {
            let mut s = new_sugg(f.line);
            if !pending_url.is_empty() {
                s.url = std::mem::take(&mut pending_url);
            }
            s
        });
        if !c.lines.contains(&f.line) {
            c.lines.push(f.line);
        }
        let keyword_line = kw_regex().is_match(lines.get(f.line).copied().unwrap_or(""))
            || pin_bare_regex().is_match(lines.get(f.line).copied().unwrap_or(""))
            || (f.line > 0 && kw_only_line_regex().is_match(lines[f.line - 1]));
        match f.kind {
            FindingKind::Username => {
                c.username = f.value.clone();
                c.strict_user = f.strict;
                c.confidence = c.confidence.max(Confidence::Low);
            }
            FindingKind::Password | FindingKind::Pin => {
                c.password = f.value.clone();
                c.is_pin = f.kind == FindingKind::Pin;
                c.confidence = c.confidence.max(if keyword_line {
                    Confidence::High
                } else {
                    Confidence::Low
                });
            }
            FindingKind::Url => {}
        }
        if !c.username.is_empty() && !c.password.is_empty() && c.confidence < Confidence::Medium {
            c.confidence = Confidence::Medium;
        }
    }
    flush(cur, &mut out);

    for s in &mut out {
        if s.label.is_empty() {
            s.label = if !s.url.is_empty() {
                label_from_url(&s.url)
            } else {
                default_label.to_string()
            };
        }
        if s.label.is_empty() {
            s.label = "Login".into();
        }
    }
    out
}

/// Scan both notes of a contact.
pub fn scan_contact(c: &Contact) -> NoteScan {
    let default_label = if !c.company.trim().is_empty() {
        c.company.trim().to_string()
    } else {
        c.display_name()
    };
    let mut suggestions = scan_note(&c.note1, "note1", &default_label);
    suggestions.extend(scan_note(&c.note2, "note2", &default_label));
    // Drop suggestions that are already saved as credentials.
    suggestions.retain(|s| {
        !c.credentials
            .iter()
            .any(|cr| !s.password.is_empty() && cr.password == s.password)
    });
    NoteScan {
        flagged: !suggestions.is_empty(),
        suggestions,
    }
}

/// Replace every password / PIN value found in `text` with bullets.
/// Used for search snippets and previews so secrets never leak into lists.
pub fn mask_secrets(text: &str) -> String {
    let mut out = text.to_string();
    let mut secrets: Vec<String> = find_secrets(text)
        .into_iter()
        .filter(|f| matches!(f.kind, FindingKind::Password | FindingKind::Pin))
        .map(|f| f.value)
        .collect();
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for s in secrets {
        if !s.is_empty() {
            out = out.replace(&s, "••••••");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_user_pass_line() {
        let s = scan_note("MyGov  user: rowan99 pass: Tr0ub4dor&3", "note1", "Default");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].username, "rowan99");
        assert_eq!(s[0].password, "Tr0ub4dor&3");
        assert_eq!(s[0].label, "MyGov");
        assert!(s[0].confidence >= Confidence::Medium);
    }

    #[test]
    fn multi_line_with_url() {
        let note =
            "www.paypal.com\nlogin = ron@example.com\npassword = Secret#2024\n\nrandom other text";
        let s = scan_note(note, "note2", "PayPal");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].url, "www.paypal.com");
        assert_eq!(s[0].username, "ron@example.com");
        assert_eq!(s[0].password, "Secret#2024");
        assert_eq!(s[0].source_field, "note2");
        assert_eq!(s[0].label, "paypal.com");
    }

    #[test]
    fn pin_variants() {
        let s = scan_note("Card PIN 4821", "note1", "Bank");
        assert_eq!(s.len(), 1);
        assert!(s[0].is_pin);
        assert_eq!(s[0].password, "4821");
        let s = scan_note("pin: 004711", "note1", "Bank");
        assert_eq!(s[0].password, "004711");
        assert!(s[0].is_pin);
        assert_eq!(s[0].confidence, Confidence::High);
    }

    #[test]
    fn keyword_on_own_line() {
        let s = scan_note("Password:\nBlueHorse77!\n", "note1", "Telstra");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].password, "BlueHorse77!");
        assert_eq!(s[0].label, "Telstra");
    }

    #[test]
    fn two_logins_in_one_note() {
        let note = "Westpac\nuser: 12345678\npwd: abc123XY\nNAB\nuser: ronnie\npwd: zz99ZZ!!";
        let s = scan_note(note, "note1", "Banks");
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].label, "Westpac");
        assert_eq!(s[1].label, "NAB");
        assert_eq!(s[1].password, "zz99ZZ!!");
    }

    #[test]
    fn plain_notes_not_flagged() {
        for note in [
            "Call after 5pm, ask for Sue. Passed on the message about the wool order.",
            "Bypass the main road; the password protected gate is on the left",
            "Delivered 23 bales on 4/3/2019",
            "",
        ] {
            assert!(
                scan_note(note, "note1", "x")
                    .iter()
                    .all(|s| s.password.is_empty()),
                "{note}"
            );
        }
    }

    #[test]
    fn lone_strong_token_low_confidence() {
        let s = scan_note("Router\nXk9#pLm2qq", "note1", "Router");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].confidence, Confidence::Low);
    }

    #[test]
    fn mask_hides_values() {
        let m = mask_secrets("bank user: bob pass: Hunter2xyz pin 9911");
        assert!(!m.contains("Hunter2xyz"));
        assert!(!m.contains("9911"));
        assert!(m.contains("bob"));
    }

    #[test]
    fn username_only() {
        let s = scan_note("login: rowan.r", "note1", "Optus");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].username, "rowan.r");
        assert_eq!(s[0].confidence, Confidence::Low);
        assert!(scan_note("email: ron@example.com", "note1", "x").is_empty());
    }

    #[test]
    fn scan_contact_skips_already_saved() {
        let mut c = Contact::new();
        c.company = "PayPal".into();
        c.note1 = "pass: Abc12345!".into();
        let scan = scan_contact(&c);
        assert!(scan.flagged);
        c.credentials.push(scan.suggestions[0].to_credential());
        assert!(!scan_contact(&c).flagged);
        assert_eq!(c.note1, "pass: Abc12345!", "note untouched");
    }
}
