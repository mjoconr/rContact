//! Moving a password from a note into a Login replaces only the password /
//! PIN value in the note with "[moved to Login: <label>]" (rVaultWiki style),
//! and the clean-up removes values earlier versions left behind.

use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::Vault;

const PW: &str = "correct horse battery";

fn create(dir: &tempfile::TempDir) -> Vault {
    let p = dir.path().join("n.vault");
    Vault::create_with_kdf(&p, "N", PW, KdfParams::insecure_for_tests()).unwrap()
}

fn contact(note1: &str, note2: &str) -> Contact {
    let mut c = Contact::new();
    c.first_name = "Sample".into();
    c.company = "Example Co".into();
    c.note1 = note1.into();
    c.note2 = note2.into();
    c
}

#[test]
fn single_line_keeps_url_and_username() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    let c = v
        .upsert_contact(contact("https://example.com user: foo pass: bar", ""))
        .unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    assert_eq!(scan.suggestions.len(), 1);
    let s = &scan.suggestions[0];
    assert_eq!(
        (s.url.as_str(), s.username.as_str(), s.password.as_str()),
        ("https://example.com", "foo", "bar")
    );
    let out = v.extract_credential(&c.id, s).unwrap();
    assert_eq!(
        out.note1,
        format!(
            "https://example.com user: foo pass: [moved to Login: {}]",
            s.label
        )
    );
    assert_eq!(out.credentials.len(), 1);
    assert_eq!(out.credentials[0].password, "bar");
    assert_eq!(out.credentials[0].username, "foo");
    assert_eq!(out.credentials[0].url, "https://example.com");
    let after = v.scan_notes(&c.id).unwrap();
    assert!(!after.flagged);
    assert_eq!(after.already_moved, 0);
}

#[test]
fn multi_line_keeps_url_and_login() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    let note =
        "www.paypal.com\nlogin = sam@example.com\npassword = Secret#2024\n\nrandom other text";
    let c = v.upsert_contact(contact("", note)).unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    let s = &scan.suggestions[0];
    assert_eq!(s.source_field, "note2");
    let out = v.extract_credential(&c.id, s).unwrap();
    assert_eq!(
        out.note2,
        "www.paypal.com\nlogin = sam@example.com\npassword = [moved to Login: paypal.com]\n\nrandom other text"
    );
    assert_eq!(out.note1, "");
    assert_eq!(out.credentials[0].password, "Secret#2024");
    assert!(!v.scan_notes(&c.id).unwrap().flagged);
}

#[test]
fn keyword_alone_on_line_keeps_label() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    let c = v
        .upsert_contact(contact("Telstra\nPassword:\nSecret123\nCall before 5", ""))
        .unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    let s = &scan.suggestions[0];
    assert_eq!(s.password, "Secret123");
    let out = v.extract_credential(&c.id, s).unwrap();
    assert_eq!(
        out.note1,
        format!(
            "Telstra\nPassword:\n[moved to Login: {}]\nCall before 5",
            s.label
        )
    );
    let after = v.scan_notes(&c.id).unwrap();
    assert!(!after.flagged, "{after:?}");
    assert_eq!(after.already_moved, 0);
}

#[test]
fn stale_span_refuses_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    let c = v
        .upsert_contact(contact("Bank pass: Abc12345! thanks", ""))
        .unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    let s = scan.suggestions[0].clone();

    // The note is edited after the scan: the value moved.
    let mut edited = v.get_contact(&c.id).unwrap().clone();
    edited.note1 = "Updated: Bank pass: Abc12345! thanks".into();
    v.upsert_contact(edited).unwrap();
    let err = v.extract_credential(&c.id, &s).unwrap_err();
    assert!(err.to_string().contains("changed"), "{err}");
    let now = v.get_contact(&c.id).unwrap();
    assert_eq!(now.note1, "Updated: Bank pass: Abc12345! thanks");
    assert!(now.credentials.is_empty(), "no login added");

    // Moving the same (already used) suggestion twice is refused too.
    let fresh = v.scan_notes(&c.id).unwrap().suggestions[0].clone();
    v.extract_credential(&c.id, &fresh).unwrap();
    assert!(v.extract_credential(&c.id, &fresh).is_err());
    let now = v.get_contact(&c.id).unwrap();
    assert_eq!(now.credentials.len(), 1, "no duplicate login");
    assert_eq!(
        now.note1,
        format!(
            "Updated: Bank pass: [moved to Login: {}] thanks",
            fresh.label
        )
    );
}

#[test]
fn several_suggestions_in_one_save_back_to_front() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    let note = "Westpac\nuser: 12345678\npwd: abc123XY\nNAB\nuser: sammy\npwd: zz99ZZ!!\nend";
    let c = v.upsert_contact(contact(note, "")).unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    assert_eq!(scan.suggestions.len(), 2);
    let out = v.extract_credentials(&c.id, &scan.suggestions).unwrap();
    assert_eq!(
        out.note1,
        "Westpac\nuser: 12345678\npwd: [moved to Login: Westpac]\nNAB\nuser: sammy\npwd: [moved to Login: NAB]\nend"
    );
    assert_eq!(out.credentials.len(), 2);
}

#[test]
fn cleanup_of_already_moved_passwords() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = create(&dir);
    // Logins moved by an older version: the values are still in the notes.
    let mut c = contact(
        "NAB user: sam pass: Zx81Spectrum! pin 4821 call Tue",
        "Password:\nZx81Spectrum!\nunrelated pass: NotSaved99 and the word Spectrum",
    );
    c.credentials
        .push(CredentialEntry::new("NAB", "", "sam", "Zx81Spectrum!"));
    c.credentials
        .push(CredentialEntry::new("Card", "", "", "4821"));
    let c = v.upsert_contact(c).unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    assert_eq!(scan.already_moved, 3);
    // NotSaved99 is not a saved Login, so it is still offered as a suggestion.
    assert_eq!(scan.suggestions.len(), 1);
    assert_eq!(scan.suggestions[0].password, "NotSaved99");

    let (out, n) = v.clean_moved_secrets(&c.id).unwrap();
    assert_eq!(n, 3);
    assert_eq!(
        out.note1,
        "NAB user: sam pass: [moved to Login: NAB] pin [moved to Login: Card] call Tue"
    );
    assert_eq!(
        out.note2,
        "Password:\n[moved to Login: NAB]\nunrelated pass: NotSaved99 and the word Spectrum"
    );
    assert_eq!(out.credentials.len(), 2);
    let stored = v.get_contact(&c.id).unwrap();
    assert_eq!(stored.credentials[0].password, "Zx81Spectrum!");
    let after = v.scan_notes(&c.id).unwrap();
    assert_eq!(after.already_moved, 0);
    // Nothing left to do: no save, nothing changes.
    let (again, n) = v.clean_moved_secrets(&c.id).unwrap();
    assert_eq!(n, 0);
    assert_eq!(again.note1, out.note1);
}
