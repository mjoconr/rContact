//! Integration tests for sharing, password history, backups and key unlock.

use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Contact, CredentialEntry, PASSWORD_HISTORY_CAP};
use rcontact_core::{Error, Vault};

const PW: &str = "source vault password";
const PW2: &str = "company vault password";

fn create(dir: &tempfile::TempDir, name: &str, pw: &str) -> (std::path::PathBuf, Vault) {
    let p = dir.path().join(format!("{name}.vault"));
    let v = Vault::create_with_kdf(&p, name, pw, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

fn person() -> Contact {
    let mut c = Contact::new();
    c.first_name = "Quinlan".into();
    c.last_name = "Sharewell".into();
    c.company = "Contoso Supplies".into();
    c.phone = "08 8111 2222".into();
    c.note1 = "home alarm code: SecretNoteAlarm77".into();
    c.note2 = "private second note xylophonic".into();
    c.credentials.push(CredentialEntry::new(
        "Bank",
        "https://bank.example",
        "quin",
        "PersonalBankPw#123",
    ));
    c
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn dirty_ids(v: &Vault) -> Vec<String> {
    v.pending_envelopes()
        .unwrap()
        .into_iter()
        .map(|e| e.record_id)
        .collect()
}

#[test]
fn share_excludes_notes_and_logins_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "Home", PW);
    let (office_path, mut office) = create(&dir, "Office", PW2);
    let c = home.upsert_contact(person()).unwrap();

    let (src, copy) = home
        .share_contact_to(&c.id, &mut office, false, false)
        .unwrap();
    assert_ne!(copy.id, c.id);
    assert_eq!(copy.last_name, "Sharewell");
    assert_eq!(copy.phone, "08 8111 2222");
    assert!(copy.note1.is_empty() && copy.note2.is_empty());
    assert!(copy.credentials.is_empty());
    assert!(copy.shared_links.is_empty());

    assert_eq!(src.shared_links.len(), 1);
    let link = &src.shared_links[0];
    assert_eq!(link.target_vault_id, office.vault_id());
    assert_eq!(link.target_vault_name, "Office");
    assert_eq!(link.target_record_id, copy.id);
    assert!(!link.include_notes && !link.include_logins);
    assert_eq!(home.search("", None)[0].shared_count, 1);

    // Both sides are queued for sync.
    assert!(dirty_ids(&home).contains(&c.id));
    assert!(dirty_ids(&office).contains(&copy.id));

    // Target copy is encrypted under the TARGET key: opens with the target
    // password only, and nothing readable lands on disk.
    drop(office);
    assert!(matches!(
        Vault::open(&office_path, PW),
        Err(Error::WrongPassword)
    ));
    let office = Vault::open(&office_path, PW2).unwrap();
    assert_eq!(office.get_contact(&copy.id).unwrap().last_name, "Sharewell");
    let bytes = std::fs::read(&office_path).unwrap();
    for needle in [
        "Sharewell",
        "Contoso",
        "08 8111 2222",
        "SecretNoteAlarm77",
        "PersonalBankPw",
        "xylophonic",
    ] {
        assert!(!contains(&bytes, needle), "plaintext {needle:?} on disk");
    }
}

#[test]
fn share_includes_notes_and_logins_when_asked_and_updates_existing_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "Home", PW);
    let (office_path, mut office) = create(&dir, "Office", PW2);
    let c = home.upsert_contact(person()).unwrap();

    let (_, first) = home
        .share_contact_to(&c.id, &mut office, false, false)
        .unwrap();
    assert_eq!(office.contact_count(), 1);

    // Edit the source and share again with notes + logins.
    let mut edited = home.get_contact(&c.id).unwrap().clone();
    edited.phone = "08 8999 0000".into();
    home.upsert_contact(edited).unwrap();
    let (src, second) = home
        .share_contact_to(&c.id, &mut office, true, true)
        .unwrap();
    assert_eq!(second.id, first.id, "same target record is updated");
    assert_eq!(office.contact_count(), 1, "no duplicate copies");
    assert_eq!(second.phone, "08 8999 0000");
    assert_eq!(second.note1, "home alarm code: SecretNoteAlarm77");
    assert_eq!(second.credentials.len(), 1);
    assert_eq!(second.credentials[0].password, "PersonalBankPw#123");
    assert_ne!(second.credentials[0].id, c.credentials[0].id);
    assert_eq!(src.shared_links.len(), 1);
    assert!(src.shared_links[0].include_notes && src.shared_links[0].include_logins);

    // Sharing again WITHOUT notes leaves the target's existing notes alone
    // (it never silently copies newer private notes).
    let mut edited = home.get_contact(&c.id).unwrap().clone();
    edited.note1 = "brand new private note".into();
    home.upsert_contact(edited).unwrap();
    let (_, third) = home
        .share_contact_to(&c.id, &mut office, false, false)
        .unwrap();
    assert_eq!(third.note1, "home alarm code: SecretNoteAlarm77");
    assert!(!third.note1.contains("brand new"));

    // Still no plaintext on disk, even with logins included.
    drop(office);
    let bytes = std::fs::read(&office_path).unwrap();
    assert!(!contains(&bytes, "PersonalBankPw"));
    assert!(!contains(&bytes, "SecretNoteAlarm77"));

    // Sharing into the same vault is refused.
    let (_, mut other) = create(&dir, "Other", PW2);
    assert!(home
        .share_contact_to("missing", &mut other, false, false)
        .is_err());
}

#[test]
fn share_into_self_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut home) = create(&dir, "Home", PW);
    let c = home.upsert_contact(person()).unwrap();
    let mut same = Vault::open(&path, PW).unwrap();
    assert!(home
        .share_contact_to(&c.id, &mut same, false, false)
        .is_err());
}

#[test]
fn password_history_records_dedups_and_caps() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "Home", PW);
    let c = v.upsert_contact(person()).unwrap();
    let login_id = c.credentials[0].id.clone();

    let set_pw = |v: &mut Vault, pw: &str| {
        let mut c = v.get_contact(&c.id).unwrap().clone();
        c.credentials[0].password = pw.into();
        v.upsert_contact(c).unwrap()
    };

    let c = set_pw(&mut v, "second");
    let h = &c.credentials[0].password_history;
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].password, "PersonalBankPw#123");
    assert!(h[0].changed_at > 0);

    // Saving without a change records nothing.
    let unchanged = v.get_contact(&c.id).unwrap().clone();
    let c = v.upsert_contact(unchanged).unwrap();
    assert_eq!(c.credentials[0].password_history.len(), 1);

    // Clearing then restoring: empty passwords are never recorded.
    let c2 = set_pw(&mut v, "");
    assert_eq!(c2.credentials[0].password_history.len(), 2);
    let c3 = set_pw(&mut v, "third");
    assert_eq!(c3.credentials[0].password_history.len(), 2);

    // A UI that sends the login without history doesn't wipe it.
    let mut stale = v.get_contact(&c.id).unwrap().clone();
    stale.credentials[0].password_history.clear();
    let c4 = v.upsert_contact(stale).unwrap();
    assert_eq!(c4.credentials[0].password_history.len(), 2);

    // Dedup against the most recent entry.
    let mut cred = c4.credentials[0].clone();
    cred.push_history("second", 1);
    assert_eq!(cred.password_history.len(), 2);

    // Cap.
    for i in 0..30 {
        set_pw(&mut v, &format!("history-secret-{i}"));
    }
    let last = v.get_contact(&c.id).unwrap();
    let h = &last.credentials[0].password_history;
    assert_eq!(h.len(), PASSWORD_HISTORY_CAP);
    assert_eq!(h.last().unwrap().password, "history-secret-28");
    assert_eq!(last.credentials[0].id, login_id);

    // Persisted and encrypted.
    drop(v);
    let v = Vault::open(&path, PW).unwrap();
    assert_eq!(
        v.get_contact(&c.id).unwrap().credentials[0]
            .password_history
            .len(),
        PASSWORD_HISTORY_CAP
    );
    let bytes = std::fs::read(&path).unwrap();
    assert!(!contains(&bytes, "history-secret-28"));
}

#[test]
fn encrypted_backup_is_consistent() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "Home", PW);
    let mut ids = Vec::new();
    for i in 0..25 {
        let mut c = person();
        c.last_name = format!("Backupson{i}");
        ids.push(v.upsert_contact(c).unwrap().id);
    }
    v.delete_contact(&ids[0]).unwrap();

    let dest = dir.path().join("backup").join("Home-backup.vault");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    v.backup_to(&dest).unwrap();
    assert!(v.backup_to(&dest).is_err(), "never overwrites");

    // Still encrypted.
    let bytes = std::fs::read(&dest).unwrap();
    assert!(!contains(&bytes, "Backupson"));
    assert!(!contains(&bytes, "PersonalBankPw"));

    // Opens with the same password and has the same content.
    let b = Vault::open(&dest, PW).unwrap();
    assert_eq!(b.vault_id(), v.vault_id());
    assert_eq!(b.contact_count(), 24);
    assert_eq!(b.raw_record_count().unwrap(), v.raw_record_count().unwrap());
    for id in &ids[1..] {
        assert_eq!(b.get_contact(id), v.get_contact(id));
    }
    assert!(matches!(
        Vault::open(&dest, "nope nope"),
        Err(Error::WrongPassword)
    ));
    // Original keeps working after the backup.
    drop(b);
    v.upsert_contact(person()).unwrap();
    drop(v);
    assert_eq!(Vault::open(&path, PW).unwrap().contact_count(), 25);
}

#[test]
fn open_with_exported_key_and_peek_id() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "Home", PW);
    v.upsert_contact(person()).unwrap();
    let key = v.export_data_key();
    let id = v.vault_id().to_string();
    drop(v);
    assert_eq!(Vault::peek_vault_id(&path).unwrap(), id);
    let v = Vault::open_with_key(&path, &key).unwrap();
    assert_eq!(v.contact_count(), 1);
    assert_eq!(v.meta().name, "Home");
    drop(v);
    let wrong = [7u8; 32];
    assert!(matches!(
        Vault::open_with_key(&path, &wrong),
        Err(Error::WrongPassword)
    ));
    assert!(Vault::open_with_key(&path, &[1, 2, 3]).is_err());
}

fn tombstone_pending(v: &Vault, id: &str) -> bool {
    v.pending_envelopes()
        .unwrap()
        .iter()
        .any(|e| e.record_id == id && e.deleted)
}

#[test]
fn move_places_in_target_and_tombstones_source() {
    let dir = tempfile::tempdir().unwrap();
    let (home_path, mut home) = create(&dir, "Home", PW);
    let (company_path, mut company) = create(&dir, "Company", PW2);
    let c = home.upsert_contact(person()).unwrap();
    let other = home.upsert_contact(Contact::new()).unwrap();

    let (moved, removed) = home
        .move_contact_to(&c.id, &mut company, false, false)
        .unwrap();
    assert!(removed);
    assert_ne!(moved.id, c.id);
    assert_eq!(moved.last_name, "Sharewell");

    // Gone from the source vault, tombstone queued for sync.
    assert!(home.get_contact(&c.id).is_none());
    assert!(tombstone_pending(&home, &c.id));
    // Other contacts untouched.
    assert!(home.get_contact(&other.id).is_some());
    assert_eq!(home.contact_count(), 1);

    // Present in the target vault, and queued there for sync.
    assert_eq!(
        company.get_contact(&moved.id).unwrap().last_name,
        "Sharewell"
    );
    assert!(dirty_ids(&company).contains(&moved.id));

    // Tombstone persists across reopen; target is encrypted under its own key.
    drop(home);
    drop(company);
    assert!(Vault::open(&home_path, PW)
        .unwrap()
        .get_contact(&c.id)
        .is_none());
    assert!(matches!(
        Vault::open(&company_path, PW),
        Err(Error::WrongPassword)
    ));
    let company = Vault::open(&company_path, PW2).unwrap();
    assert_eq!(company.contact_count(), 1);
    let bytes = std::fs::read(&company_path).unwrap();
    for needle in [
        "Sharewell",
        "Contoso",
        "08 8111 2222",
        "SecretNoteAlarm77",
        "PersonalBankPw",
    ] {
        assert!(!contains(&bytes, needle), "plaintext {needle:?} on disk");
    }
}

#[test]
fn move_respects_include_notes_and_logins() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "Home", PW);
    let (_, mut company) = create(&dir, "Company", PW2);
    let a = home.upsert_contact(person()).unwrap();
    let b = home.upsert_contact(person()).unwrap();

    // Excluded (default): target has no notes / logins.
    let (ta, removed) = home
        .move_contact_to(&a.id, &mut company, false, false)
        .unwrap();
    assert!(removed);
    assert!(ta.note1.is_empty() && ta.note2.is_empty());
    assert!(ta.credentials.is_empty());
    assert!(ta.call_log.is_empty());

    // Included: target has notes and logins.
    let (tb, removed) = home
        .move_contact_to(&b.id, &mut company, true, true)
        .unwrap();
    assert!(removed);
    assert_eq!(tb.note1, "home alarm code: SecretNoteAlarm77");
    assert_eq!(tb.note2, "private second note xylophonic");
    assert_eq!(tb.credentials.len(), 1);
    assert_eq!(tb.credentials[0].password, "PersonalBankPw#123");
    assert_eq!(company.contact_count(), 2);
    assert_eq!(home.contact_count(), 0);
}

#[test]
fn move_updates_an_existing_linked_copy_instead_of_duplicating() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "Home", PW);
    let (_, mut company) = create(&dir, "Company", PW2);
    let c = home.upsert_contact(person()).unwrap();

    // Earlier: shared (copy kept), with notes included.
    let (_, shared) = home
        .share_contact_to(&c.id, &mut company, true, false)
        .unwrap();
    assert_eq!(company.contact_count(), 1);

    // Later: move, notes NOT included → the linked copy is updated, its notes kept.
    let (moved, removed) = home
        .move_contact_to(&c.id, &mut company, false, true)
        .unwrap();
    assert!(removed);
    assert_eq!(moved.id, shared.id);
    assert_eq!(company.contact_count(), 1);
    assert_eq!(moved.note1, "home alarm code: SecretNoteAlarm77");
    assert_eq!(moved.credentials.len(), 1);
    assert!(home.get_contact(&c.id).is_none());
    assert!(tombstone_pending(&home, &c.id));
}

#[test]
fn keep_copy_preserves_linked_copy_behaviour() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "Home", PW);
    let (_, mut company) = create(&dir, "Company", PW2);
    let c = home.upsert_contact(person()).unwrap();

    let out = home
        .transfer_contact_to(&c.id, &mut company, false, false, true)
        .unwrap();
    assert!(!out.source_removed);
    let src = out.source.expect("source kept");
    assert_eq!(src.shared_links.len(), 1);
    assert_eq!(src.shared_links[0].target_record_id, out.target.id);
    assert!(home.get_contact(&c.id).is_some());
    assert!(!tombstone_pending(&home, &c.id));
}
