//! Recently Deleted (trash) behaviour: hide, restore, purge, expiry and sync.

use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::{now_ms, Error, Vault};

const PW: &str = "trash test password";
const DAY: i64 = 24 * 60 * 60 * 1000;

fn create(dir: &tempfile::TempDir, name: &str) -> (std::path::PathBuf, Vault) {
    let p = dir.path().join(format!("{name}.vault"));
    let v = Vault::create_with_kdf(&p, name, PW, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

fn person(last: &str) -> Contact {
    let mut c = Contact::new();
    c.first_name = "Trina".into();
    c.last_name = last.into();
    c.company = "Wombat Works".into();
    c.phone = "08 8000 1111".into();
    c.note1 = "keep this note".into();
    c.credentials.push(CredentialEntry::new(
        "Bank",
        "https://bank.example",
        "tri",
        "Pw#12345",
    ));
    c
}

fn tombstone_ids(v: &Vault) -> Vec<String> {
    v.pending_envelopes()
        .unwrap()
        .into_iter()
        .filter(|e| e.deleted)
        .map(|e| e.record_id)
        .collect()
}

#[test]
fn trash_hides_contact_and_lists_it_in_trash() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut v) = create(&dir, "v");
    let a = v.upsert_contact(person("Alpha")).unwrap();
    let b = v.upsert_contact(person("Bravo")).unwrap();
    assert_eq!(v.contact_count(), 2);

    v.trash_contact(&a.id).unwrap();

    assert_eq!(v.contact_count(), 1);
    assert_eq!(v.trash_count(), 1);
    assert_eq!(v.list().len(), 1);
    assert_eq!(v.list()[0].id, b.id);
    assert!(v.search("alpha", None).is_empty());
    assert!(v.search("", Some("A")).is_empty());
    assert_eq!(v.contacts().count(), 1);
    let trashed = v.list_trashed().unwrap();
    assert_eq!(trashed.len(), 1);
    assert_eq!(trashed[0].id, a.id);
    assert!(trashed[0].deleted_at.is_some());
    // Still readable by id (needed for restore) but flagged.
    assert!(v.get_contact(&a.id).unwrap().is_trashed());
    // Not a tombstone: nothing was permanently deleted.
    assert!(tombstone_ids(&v).is_empty());
    // Trashing again keeps the original deletion time.
    let when = trashed[0].deleted_at;
    v.trash_contact(&a.id).unwrap();
    assert_eq!(v.list_trashed().unwrap()[0].deleted_at, when);
    assert!(matches!(v.trash_contact("nope"), Err(Error::NotFound(_))));
}

#[test]
fn trash_is_sorted_newest_first_and_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "v");
    let mut old = person("Old");
    old.deleted_at = Some(now_ms() - 5 * DAY);
    let old = v.upsert_contact(old).unwrap();
    let new = v.upsert_contact(person("New")).unwrap();
    v.trash_contact(&new.id).unwrap();
    let ids: Vec<_> = v
        .list_trashed()
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, vec![new.id.clone(), old.id.clone()]);
    drop(v);

    let v = Vault::open(&path, PW).unwrap();
    assert_eq!(v.contact_count(), 0);
    assert_eq!(v.trash_count(), 2);
    assert!(v.list().is_empty());
}

#[test]
fn restore_brings_everything_back() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut v) = create(&dir, "v");
    let a = v.upsert_contact(person("Alpha")).unwrap();
    v.trash_contact(&a.id).unwrap();

    let r = v.restore_contact(&a.id).unwrap();
    assert!(r.deleted_at.is_none());
    assert_eq!(v.contact_count(), 1);
    assert_eq!(v.trash_count(), 0);
    assert_eq!(v.search("alpha", None).len(), 1);
    let c = v.get_contact(&a.id).unwrap();
    assert_eq!(c.first_name, "Trina");
    assert_eq!(c.note1, "keep this note");
    assert_eq!(c.credentials.len(), 1);
    assert_eq!(c.credentials[0].password, "Pw#12345");
    // Restoring an active contact is a harmless no-op.
    assert!(v.restore_contact(&a.id).is_ok());
    assert!(matches!(v.restore_contact("nope"), Err(Error::NotFound(_))));
}

#[test]
fn purge_and_empty_trash_write_permanent_tombstones() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut v) = create(&dir, "v");
    let a = v.upsert_contact(person("Alpha")).unwrap();
    let b = v.upsert_contact(person("Bravo")).unwrap();
    let c = v.upsert_contact(person("Charlie")).unwrap();

    // Active contacts can't skip the trash.
    assert!(matches!(v.purge_contact(&a.id), Err(Error::Invalid(_))));
    assert!(v.get_contact(&a.id).is_some());

    v.trash_contact(&a.id).unwrap();
    v.trash_contact(&b.id).unwrap();
    v.purge_contact(&a.id).unwrap();
    assert!(v.get_contact(&a.id).is_none());
    assert_eq!(tombstone_ids(&v), vec![a.id.clone()]);
    assert_eq!(v.trash_count(), 1);
    assert!(matches!(v.purge_contact(&a.id), Err(Error::NotFound(_))));

    assert_eq!(v.empty_trash().unwrap(), 1);
    assert_eq!(v.trash_count(), 0);
    let mut t = tombstone_ids(&v);
    t.sort();
    let mut want = vec![a.id.clone(), b.id.clone()];
    want.sort();
    assert_eq!(t, want);
    // The active contact is untouched, and an empty trash is a no-op.
    assert!(v.get_contact(&c.id).is_some());
    assert_eq!(v.contact_count(), 1);
    assert_eq!(v.empty_trash().unwrap(), 0);
}

#[test]
fn purge_expired_trash_respects_retention() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut v) = create(&dir, "v");
    let mut stale = person("Stale");
    stale.deleted_at = Some(now_ms() - 31 * DAY);
    let stale = v.upsert_contact(stale).unwrap();
    let mut fresh = person("Fresh");
    fresh.deleted_at = Some(now_ms() - 29 * DAY);
    let fresh = v.upsert_contact(fresh).unwrap();
    let today = v.upsert_contact(person("Today")).unwrap();
    v.trash_contact(&today.id).unwrap();
    let active = v.upsert_contact(person("Active")).unwrap();

    assert_eq!(v.purge_expired_trash(30).unwrap(), 1);
    assert!(v.get_contact(&stale.id).is_none());
    assert_eq!(tombstone_ids(&v), vec![stale.id.clone()]);
    assert!(v.get_contact(&fresh.id).is_some());
    assert!(v.get_contact(&today.id).is_some());
    assert!(v.get_contact(&active.id).is_some());
    assert_eq!(v.trash_count(), 2);
    // Nothing more to purge.
    assert_eq!(v.purge_expired_trash(30).unwrap(), 0);
}

#[test]
fn trash_and_restore_sync_between_devices() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut a) = create(&dir, "a");
    let c = a.upsert_contact(person("Synced")).unwrap();
    let p = dir.path().join("b.vault");
    let mut b = Vault::create_from_bundle(&p, a.key_bundle().clone(), PW).unwrap();
    let envs = a.pending_envelopes().unwrap();
    b.apply_remote(&envs).unwrap();
    a.mark_pushed(&envs).unwrap();
    assert_eq!(b.contact_count(), 1);

    // A trashes → B sees it trashed (not deleted), with the encrypted record intact.
    a.trash_contact(&c.id).unwrap();
    let envs = a.pending_envelopes().unwrap();
    assert!(
        envs.iter().all(|e| !e.deleted),
        "trash must not be a tombstone"
    );
    b.apply_remote(&envs).unwrap();
    a.mark_pushed(&envs).unwrap();
    assert_eq!(b.contact_count(), 0);
    assert_eq!(b.trash_count(), 1);
    assert!(b.list().is_empty());
    assert_eq!(b.get_contact(&c.id).unwrap().credentials.len(), 1);

    // B restores → A sees it active again.
    b.restore_contact(&c.id).unwrap();
    let envs = b.pending_envelopes().unwrap();
    a.apply_remote(&envs).unwrap();
    b.mark_pushed(&envs).unwrap();
    assert_eq!(a.contact_count(), 1);
    assert_eq!(a.trash_count(), 0);
    assert_eq!(a.search("synced", None).len(), 1);
    assert!(a.get_contact(&c.id).unwrap().deleted_at.is_none());

    // B trashes + purges → A gets a permanent tombstone.
    b.trash_contact(&c.id).unwrap();
    b.purge_contact(&c.id).unwrap();
    let envs = b.pending_envelopes().unwrap();
    a.apply_remote(&envs).unwrap();
    assert!(a.get_contact(&c.id).is_none());
    assert_eq!(a.contact_count(), 0);
}

#[test]
fn concurrent_trash_and_edit_keeps_both_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut a) = create(&dir, "a");
    let c = a.upsert_contact(person("Both")).unwrap();
    let p = dir.path().join("b.vault");
    let mut b = Vault::create_from_bundle(&p, a.key_bundle().clone(), PW).unwrap();
    let envs = a.pending_envelopes().unwrap();
    b.apply_remote(&envs).unwrap();
    a.mark_pushed(&envs).unwrap();
    b.mark_pushed(&b.pending_envelopes().unwrap()).unwrap();

    a.trash_contact(&c.id).unwrap();
    let mut edited = b.get_contact(&c.id).unwrap().clone();
    edited.phone = "08 9999 0000".into();
    b.upsert_contact(edited).unwrap();

    let ea = a.pending_envelopes().unwrap();
    let eb = b.pending_envelopes().unwrap();
    a.apply_remote(&eb).unwrap();
    b.apply_remote(&ea).unwrap();
    for v in [&a, &b] {
        let got = v.get_contact(&c.id).unwrap();
        assert!(got.deleted_at.is_some(), "trash survives the merge");
        assert_eq!(got.phone, "08 9999 0000", "edit survives the merge");
    }
}

#[test]
fn trashed_contacts_cannot_be_moved_and_move_still_tombstones() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut home) = create(&dir, "home");
    let (_, mut work) = create(&dir, "work");
    let a = home.upsert_contact(person("Alpha")).unwrap();
    let b = home.upsert_contact(person("Bravo")).unwrap();
    home.trash_contact(&a.id).unwrap();
    assert!(matches!(
        home.move_contact_to(&a.id, &mut work, true, true),
        Err(Error::NotFound(_))
    ));
    assert_eq!(work.contact_count(), 0);

    let (_, removed) = home.move_contact_to(&b.id, &mut work, true, true).unwrap();
    assert!(removed);
    assert!(home.get_contact(&b.id).is_none());
    assert!(tombstone_ids(&home).contains(&b.id));
    assert_eq!(work.contact_count(), 1);
}

#[test]
fn old_records_without_deleted_at_still_load() {
    let json = r#"{"id":"x","last_name":"Legacy"}"#;
    let c: Contact = serde_json::from_str(json).unwrap();
    assert!(c.deleted_at.is_none());
    let out = serde_json::to_string(&c).unwrap();
    assert!(!out.contains("deleted_at"), "key omitted while active");
}
