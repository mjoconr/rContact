//! Login passwords stay out of the web view, and saving a contact whose
//! passwords were never revealed keeps the stored passwords intact.

use rcontact_core::crypto::KdfParams;
use rcontact_core::lock::{LockMode, LockSettings};
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::redact::{self, PASSWORD_MASK};
use rcontact_core::Vault;

const PW: &str = "correct horse battery";

fn create(dir: &tempfile::TempDir) -> (std::path::PathBuf, Vault) {
    let p = dir.path().join("t.vault");
    let v = Vault::create_with_kdf(&p, "T", PW, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

fn with_login() -> Contact {
    let mut c = Contact::new();
    c.first_name = "Sample".into();
    c.credentials.push(CredentialEntry::new(
        "Shop",
        "https://shop.example",
        "buyer",
        "Stored-Pass-1",
    ));
    c
}

#[test]
fn saving_an_unrevealed_contact_never_clobbers_passwords() {
    let dir = tempfile::tempdir().unwrap();
    let (p, mut v) = create(&dir);
    let saved = v.upsert_contact(with_login()).unwrap();
    // Change the password once so there is history to protect as well.
    let mut c = saved.clone();
    c.credentials[0].password = "Stored-Pass-2".into();
    let saved = v.upsert_contact(c).unwrap();
    assert_eq!(saved.credentials[0].password_history.len(), 1);

    // What the UI gets: masked password and history.
    let ui = redact::redacted(saved.clone());
    assert_eq!(ui.credentials[0].password, PASSWORD_MASK);
    assert_eq!(
        ui.credentials[0].password_history[0].password,
        PASSWORD_MASK
    );

    // The UI edits the username and notes, then saves without revealing.
    let mut edited = ui.clone();
    edited.credentials[0].username = "buyer-renamed".into();
    edited.note1 = "edited note".into();
    let back = v.upsert_contact(edited).unwrap();
    assert_eq!(back.credentials[0].password, "Stored-Pass-2");
    assert_eq!(back.credentials[0].username, "buyer-renamed");
    assert_eq!(
        back.credentials[0].password_history.len(),
        1,
        "no mask pushed into history"
    );
    assert_eq!(
        back.credentials[0].password_history[0].password,
        "Stored-Pass-1"
    );

    // A brand-new login added in the same edit is stored as typed.
    let mut more = redact::redacted(back.clone());
    more.credentials
        .push(CredentialEntry::new("Mail", "", "me", "Typed-Pass-3"));
    let back = v.upsert_contact(more).unwrap();
    assert_eq!(back.credentials[0].password, "Stored-Pass-2");
    assert_eq!(back.credentials[1].password, "Typed-Pass-3");

    // Survives reopening: the mask never reached the vault file.
    drop(v);
    let v = Vault::open(&p, PW).unwrap();
    let c = v.get_contact(&back.id).unwrap();
    assert_eq!(c.credentials[0].password, "Stored-Pass-2");
    assert!(c
        .credentials
        .iter()
        .all(|cr| !redact::is_masked(&cr.password)
            && cr
                .password_history
                .iter()
                .all(|h| !redact::is_masked(&h.password))));
}

#[test]
fn replacing_a_masked_password_records_history() {
    let dir = tempfile::tempdir().unwrap();
    let (_p, mut v) = create(&dir);
    let saved = v.upsert_contact(with_login()).unwrap();
    let mut ui = redact::redacted(saved);
    ui.credentials[0].password = "Replaced-Pass-9".into();
    let back = v.upsert_contact(ui).unwrap();
    assert_eq!(back.credentials[0].password, "Replaced-Pass-9");
    assert_eq!(back.credentials[0].password_history.len(), 1);
    assert_eq!(
        back.credentials[0].password_history[0].password,
        "Stored-Pass-1"
    );
}

#[test]
fn a_mask_for_an_unknown_login_is_refused_and_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (_p, mut v) = create(&dir);
    let saved = v.upsert_contact(with_login()).unwrap();
    let mut ui = redact::redacted(saved.clone());
    ui.credentials[0].id = "not-a-real-login".into();
    assert!(v.upsert_contact(ui).is_err());
    assert_eq!(
        v.get_contact(&saved.id).unwrap().credentials[0].password,
        "Stored-Pass-1"
    );
}

#[test]
fn lock_settings_are_stored_encrypted_per_vault() {
    let dir = tempfile::tempdir().unwrap();
    let (p, mut v) = create(&dir);
    assert_eq!(v.lock_settings().unwrap(), LockSettings::default());
    let stored = v
        .set_lock_settings(&LockSettings {
            lock_mode: LockMode::Idle,
            auto_lock_minutes: 0,
            secret_unlock_minutes: 5,
        })
        .unwrap();
    assert_eq!(stored.auto_lock_minutes, 1, "clamped");
    drop(v);
    let v = Vault::open(&p, PW).unwrap();
    let s = v.lock_settings().unwrap();
    assert_eq!(s.lock_mode, LockMode::Idle);
    assert_eq!(s.auto_lock_minutes, 1);
    assert_eq!(s.secret_unlock_minutes, 5);
    drop(v);
    // Not stored in clear text.
    let conn = rusqlite::Connection::open(&p).unwrap();
    let raw: Vec<u8> = conn
        .query_row(
            "SELECT value FROM local_state WHERE key = 'lock_settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("lock_mode"));
}
