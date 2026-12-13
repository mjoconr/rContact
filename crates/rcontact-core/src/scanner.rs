//! Heuristic scanner that spots passwords / PINs / usernames typed into the
//! free-text Notes fields (a common habit in old phone books) and turns
//! them into one-click [`CredentialSuggestion`]s.
//!
//! The scanner itself never modifies data. It records the exact UTF-8 byte
//! range of every password / PIN value it finds, so that "Move into a Login"
//! ([`crate::Vault::extract_credential`]) can create an encrypted
//! [`CredentialEntry`] and replace **only that value** in the note with
//! `[moved to Login: <label>]`, leaving the URL, username, labels and the rest
//! of the note exactly as they were. Values that earlier versions already
//! copied into a Login but left in the note are found by [`moved_secrets`].

use std::borrow::Cow;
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
    /// Byte offset of `value` inside the scanned note (start, inclusive).
    #[serde(default)]
    pub start: usize,
    /// Byte offset of `value` inside the scanned note (end, exclusive).
    #[serde(default)]
    pub end: usize,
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
    /// Exact UTF-8 byte range (`value_start..value_end`) of `password` inside
    /// the source note. Used to replace just the value when it is moved into a
    /// Login. `None` for username-only suggestions.
    #[serde(default)]
    pub value_start: Option<usize>,
    #[serde(default)]
    pub value_end: Option<usize>,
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
    /// Passwords / PINs that are already saved as a Login on this contact but
    /// are still sitting verbatim in a note (moved by an earlier version that
    /// left the note untouched). See [`moved_secrets`].
    #[serde(default)]
    pub already_moved: usize,
}

/// A password / PIN value in a note that is already saved as one of the
/// contact's Logins. Carries no secret, only where it is and which Login has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedSecret {
    /// `"note1"` or `"note2"`.
    pub source_field: String,
    /// Label of the Login that already holds this value.
    pub label: String,
    pub value_start: usize,
    pub value_end: usize,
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

/// Marker the app writes into a note in place of a password / PIN it moved
/// into a Login, e.g. `[moved to Login: NAB]`.
#[allow(clippy::expect_used)]
fn marker_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\[moved to login(?::[^\]\r\n]*)?\]").expect(STATIC_RE))
}

/// Stand-in byte for marker text while scanning (not whitespace, so a
/// "Password: [moved to Login]" line is not mistaken for a keyword-only line).
const MASK: char = '\u{1}';

/// Hide `[moved to Login: ...]` markers from the heuristics so they are never
/// re-flagged as passwords or usernames. Byte offsets stay identical.
fn mask_markers(note: &str) -> Cow<'_, str> {
    if !marker_regex().is_match(note) {
        return Cow::Borrowed(note);
    }
    let mut bytes = note.as_bytes().to_vec();
    for m in marker_regex().find_iter(note) {
        for b in &mut bytes[m.range()] {
            *b = MASK as u8;
        }
    }
    // Whole UTF-8 sequences were replaced by ASCII, so this cannot fail.
    Cow::Owned(String::from_utf8(bytes).unwrap_or_else(|_| note.to_string()))
}

/// Lines of `note` (same split as [`str::lines`]) with each line's byte offset.
fn lines_with_offsets(note: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut pos = 0;
    for raw in note.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line.strip_suffix('\r').unwrap_or(line);
        out.push((pos, line));
        pos += raw.len();
    }
    out
}

/// Byte offset of `inner` (a subslice of `outer`) inside `outer`.
fn offset_in(outer: &str, inner: &str) -> usize {
    (inner.as_ptr() as usize).saturating_sub(outer.as_ptr() as usize)
}

/// Text written into a note in place of a moved password / PIN.
pub fn moved_marker(label: &str) -> String {
    let clean: String = label
        .chars()
        .filter(|c| !matches!(*c, '[' | ']' | '\r' | '\n' | MASK))
        .collect();
    let clean: String = clean.trim().chars().take(60).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "[moved to Login]".to_string()
    } else {
        format!("[moved to Login: {clean}]")
    }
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

/// Find raw hits in one note. Every [`Finding`] carries the exact byte range
/// of its value inside `note`; `[moved to Login: ...]` markers are ignored.
pub fn find_secrets(note: &str) -> Vec<Finding> {
    let masked = mask_markers(note);
    let lines = lines_with_offsets(&masked);
    let mut out = Vec::new();
    let mut skip_next = false;
    for (i, &(off, line)) in lines.iter().enumerate() {
        if skip_next {
            skip_next = false;
            // value line consumed by previous "Password:" style line
            continue;
        }
        let mut line_hits = 0;
        for cap in kw_regex().captures_iter(line) {
            let Some(val) = cap.name("val") else {
                continue;
            };
            if val.as_str().contains(MASK) {
                // "pass: [moved to Login: X]" - already handled.
                line_hits += 1;
                continue;
            }
            let kind = if cap.name("pin").is_some() {
                FindingKind::Pin
            } else if cap.name("pw").is_some() {
                FindingKind::Password
            } else {
                FindingKind::Username
            };
            let value = clean_value(val.as_str());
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
            // `clean_value` only trims the end of a whitespace-free token,
            // so the cleaned value starts where the capture starts.
            let start = off + val.start();
            out.push(Finding {
                kind,
                end: start + value.len(),
                value,
                line: i,
                strict,
                start,
            });
            line_hits += 1;
        }
        for cap in pin_bare_regex().captures_iter(line) {
            let Some(val) = cap.name("val") else {
                continue;
            };
            out.push(Finding {
                kind: FindingKind::Pin,
                value: val.as_str().to_string(),
                line: i,
                strict: false,
                start: off + val.start(),
                end: off + val.end(),
            });
            line_hits += 1;
        }
        if line_hits == 0 {
            if let Some(cap) = kw_only_line_regex().captures(line) {
                // "Password" on its own line → value is the next line's first token
                if let Some(&(next_off, next)) = lines.get(i + 1) {
                    if let Some(tok) = next.split_whitespace().next() {
                        if tok.contains(MASK) {
                            skip_next = true;
                            line_hits += 1;
                        } else {
                            let kind = if cap.name("pin").is_some()
                                && tok.chars().all(|c| c.is_ascii_digit())
                            {
                                FindingKind::Pin
                            } else if cap.name("user").is_some() || cap.name("acct").is_some() {
                                FindingKind::Username
                            } else {
                                FindingKind::Password
                            };
                            let value = clean_value(tok);
                            let start = next_off + offset_in(next, tok);
                            out.push(Finding {
                                kind,
                                end: start + value.len(),
                                value,
                                line: i + 1,
                                strict: cap.name("user").is_some(),
                                start,
                            });
                            skip_next = true;
                            line_hits += 1;
                        }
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
            let value = clean_value(m.as_str());
            let start = off + m.start();
            out.push(Finding {
                kind: FindingKind::Url,
                end: start + value.len(),
                value,
                line: i,
                strict: false,
                start,
            });
        }
        if line_hits == 0 {
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.len() == 1 && looks_like_strong_token(toks[0]) {
                let start = off + offset_in(line, toks[0]);
                out.push(Finding {
                    kind: FindingKind::Password,
                    value: toks[0].to_string(),
                    line: i,
                    strict: false,
                    start,
                    end: start + toks[0].len(),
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
        if !pre.is_empty()
            && pre.len() <= 40
            && !pre.contains(MASK)
            && kw_regex().find(pre).is_none()
        {
            return Some(pre.to_string());
        }
    }
    if line == 0 {
        return None;
    }
    let prev = lines[line - 1].trim().trim_end_matches(':').trim();
    if prev.is_empty()
        || prev.contains(MASK)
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
    let masked = mask_markers(note);
    let lines: Vec<&str> = lines_with_offsets(&masked)
        .into_iter()
        .map(|(_, l)| l)
        .collect();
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
        value_start: None,
        value_end: None,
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
                c.value_start = Some(f.start);
                c.value_end = Some(f.end);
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
    // Drop suggestions that are already saved as credentials (including the
    // username-only leftover once a moved password was replaced by a marker).
    suggestions.retain(|s| {
        !c.credentials.iter().any(|cr| {
            if s.password.is_empty() {
                !s.username.is_empty() && cr.username == s.username
            } else {
                cr.password == s.password
            }
        })
    });
    NoteScan {
        flagged: !suggestions.is_empty(),
        suggestions,
        already_moved: moved_secrets(c).len(),
    }
}

/// Passwords / PINs the scanner finds in `note1` / `note2` whose exact value is
/// already saved as one of this contact's Logins (left behind by versions that
/// copied the value without touching the note). Only scanner-detected secret
/// values with an exact match are returned, never arbitrary words.
pub fn moved_secrets(c: &Contact) -> Vec<MovedSecret> {
    let mut out: Vec<MovedSecret> = Vec::new();
    for (field, note) in [("note1", &c.note1), ("note2", &c.note2)] {
        for f in find_secrets(note) {
            if !matches!(f.kind, FindingKind::Password | FindingKind::Pin) || f.value.is_empty() {
                continue;
            }
            if note.get(f.start..f.end) != Some(f.value.as_str()) {
                continue;
            }
            let Some(cr) = c
                .credentials
                .iter()
                .find(|cr| !cr.password.is_empty() && cr.password == f.value)
            else {
                continue;
            };
            let overlaps = out
                .iter()
                .any(|m| m.source_field == field && f.start < m.value_end && m.value_start < f.end);
            if !overlaps {
                out.push(MovedSecret {
                    source_field: field.to_string(),
                    label: cr.label.clone(),
                    value_start: f.start,
                    value_end: f.end,
                });
            }
        }
    }
    out
}

/// Replace byte ranges of `note` with new text, back-to-front so earlier
/// offsets stay valid. Returns `None` when a range is out of bounds, not on a
/// character boundary, or overlaps another range.
pub fn replace_spans(note: &str, spans: &[(usize, usize, String)]) -> Option<String> {
    let mut sorted: Vec<&(usize, usize, String)> = spans.iter().collect();
    sorted.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut out = note.to_string();
    let mut limit = note.len();
    for (start, end, text) in sorted {
        if start > end || *end > limit || note.get(*start..*end).is_none() {
            return None;
        }
        out.replace_range(*start..*end, text);
        limit = *start;
    }
    Some(out)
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

    fn span_of(note: &str, s: &CredentialSuggestion) -> String {
        note[s.value_start.unwrap()..s.value_end.unwrap()].to_string()
    }

    #[test]
    fn spans_are_exact_for_every_pattern() {
        // inline key: value (with trailing punctuation trimmed)
        let note = "https://example.com user: foo pass: bar.";
        let s = scan_note(note, "note1", "x");
        assert_eq!(s[0].password, "bar");
        assert_eq!(span_of(note, &s[0]), "bar");
        // bare "pin 1234"
        let note = "Card PIN 4821 for the visa";
        let s = scan_note(note, "note1", "x");
        assert_eq!(span_of(note, &s[0]), "4821");
        // keyword alone on its line, value on the next (CRLF too)
        let note = "Telstra
Password:
  Secret123 extra
";
        let s = scan_note(note, "note1", "x");
        assert_eq!(s[0].password, "Secret123");
        assert_eq!(span_of(note, &s[0]), "Secret123");
        // lone strong token, multi-byte text before it
        let note = "Café ☕ router
Xk9#pLm2qq";
        let s = scan_note(note, "note2", "x");
        assert_eq!(span_of(note, &s[0]), "Xk9#pLm2qq");
        // multi-line
        let note = "www.paypal.com
login = sam@example.com
password = Secret#2024
";
        let s = scan_note(note, "note1", "x");
        assert_eq!(span_of(note, &s[0]), "Secret#2024");
    }

    #[test]
    fn markers_are_never_flagged_again() {
        for note in [
            "MyGov login: sam42 password: [moved to Login: MyGov]",
            "Password:
[moved to Login: Telstra]
other text here",
            "[moved to Login]",
            "pin [moved to Login: Bank]",
        ] {
            let s = scan_note(note, "note1", "x");
            assert!(s.iter().all(|x| x.password.is_empty()), "{note}: {s:?}");
            assert!(
                s.iter().all(|x| !x.username.contains("moved")),
                "{note}: {s:?}"
            );
        }
    }

    #[test]
    fn marker_text_is_sanitised() {
        assert_eq!(moved_marker("NAB"), "[moved to Login: NAB]");
        assert_eq!(moved_marker("  "), "[moved to Login]");
        assert_eq!(
            moved_marker(
                "a]b[c
d"
            ),
            "[moved to Login: abcd]"
        );
    }

    #[test]
    fn replace_spans_back_to_front() {
        let note = "a: 111 b: 222 c: 333";
        let out = replace_spans(
            note,
            &[
                (3, 6, "X".into()),
                (17, 20, "ZZZZ".into()),
                (10, 13, "".into()),
            ],
        )
        .unwrap();
        assert_eq!(out, "a: X b:  c: ZZZZ");
        assert!(replace_spans(note, &[(3, 6, "X".into()), (5, 8, "Y".into())]).is_none());
        assert!(replace_spans(note, &[(3, 99, "X".into())]).is_none());
        assert!(replace_spans("é", &[(1, 2, "X".into())]).is_none());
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
