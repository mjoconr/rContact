//! Encrypted vault integration tests.

use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Address, Contact, CredentialEntry, LabeledValue};
use rcontact_core::{Error, Vault};

const PW: &str = "correct horse battery";

fn sample() -> Contact {
    let mut c = Contact::new();
    c.first_name = "Rowan".into();
    c.last_name = "Oconnorson".into();
    c.company = "Fabrikam Pty Ltd".into();
    c.address = Address {
        label: "Main".into(),
        street: "12 Merino Street".into(),
        city: "Adelaide".into(),
        ..Default::default()
    };
    c.phone = "08 8123 4567".into();
    c.phones.push(LabeledValue::new("Mobile", "0412 999 888"));
    c.categories.push("Family Secrets Category".into());
    c.note1 = "MyGov login: ronnie42 password: PlainTextPw!42".into();
    c.note2 = "second note zebracorn".into();
    c.custom[0] = "custom-value-quokka".into();
    c.credentials.push(CredentialEntry::new(
        "PayPal",
        "https://paypal.com",
        "ron@example.com",
        "VeryHiddenPass#9",
    ));
    c
}

fn create(dir: &tempfile::TempDir, name: &str) -> (std::path::PathBuf, Vault) {
    let p = dir.path().join(format!("{name}.vault"));
    let v = Vault::create_with_kdf(&p, name, PW, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

#[test]
fn crud_and_persistence() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "Home Contacts");
    assert_eq!(v.meta().name, "Home Contacts");
    let c = v.upsert_contact(sample()).unwrap();
    assert!(c.updated_at > 0);
    assert_eq!(c.device_id, v.device_id());
    let mut other = Contact::new();
    other.company = "Bunnings".into();
    let other = v.upsert_contact(other).unwrap();
    assert_eq!(v.contact_count(), 2);

    // update
    let mut c2 = v.get_contact(&c.id).unwrap().clone();
    c2.phone = "08 0000 1111".into();
    let c2 = v.upsert_contact(c2).unwrap();
    assert!(c2.updated_at > c.updated_at);

    // delete
    v.delete_contact(&other.id).unwrap();
    assert_eq!(v.contact_count(), 1);
    assert!(v.get_contact(&other.id).is_none());
    drop(v);

    // reopen
    let v = Vault::open(&path, PW).unwrap();
    assert_eq!(v.meta().name, "Home Contacts");
    assert_eq!(v.contact_count(), 1);
    let got = v.get_contact(&c.id).unwrap();
    assert_eq!(got.phone, "08 0000 1111");
    assert_eq!(got.credentials[0].password, "VeryHiddenPass#9");
    assert_eq!(got.note1, sample().note1);
    assert_eq!(v.search("", Some("F")).len(), 1); // letter follows the company (Fabrikam)
}

#[test]
fn wrong_password_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (path, v) = create(&dir, "v");
    drop(v);
    assert!(matches!(
        Vault::open(&path, "nope"),
        Err(Error::WrongPassword)
    ));
    assert!(Vault::open(&path, PW).is_ok());
}

#[test]
fn no_plaintext_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "SecretVaultNameXyz");
    v.upsert_contact(sample()).unwrap();
    v.set_sync_config(&rcontact_core::vault::SyncConfig {
        server_url: "https://sync.example.com".into(),
        token: "sync-token-should-be-hidden".into(),
    })
    .unwrap();
    drop(v);
    let bytes = std::fs::read(&path).unwrap();
    let hay = String::from_utf8_lossy(&bytes).to_lowercase();
    for needle in [
        "rowan",
        "oconnorson",
        "fabrikam",
        "merino",
        "adelaide",
        "08 8123 4567",
        "0412 999 888",
        "family secrets",
        "plaintextpw",
        "veryhiddenpass",
        "ronnie42",
        "paypal",
        "zebracorn",
        "quokka",
        "mygov",
        "secretvaultnamexyz",
        "sync-token",
        "sync.example.com",
        "mobile",
    ] {
        assert!(
            !hay.contains(needle),
            "plaintext '{needle}' found in vault file"
        );
    }
    // no stray journal files either
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
}

#[test]
fn tampered_record_detected() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "v");
    let c = v.upsert_contact(sample()).unwrap();
    drop(v);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let mut ct: Vec<u8> = conn
            .query_row(
                "SELECT ciphertext FROM records WHERE record_id = ?1",
                [&c.id],
                |r| r.get(0),
            )
            .unwrap();
        let n = ct.len();
        ct[n / 2] ^= 0x01;
        conn.execute(
            "UPDATE records SET ciphertext = ?1 WHERE record_id = ?2",
            rusqlite::params![ct, c.id],
        )
        .unwrap();
    }
    // Detected: the tampered record is never loaded. It is quarantined (and
    // reported) instead of blocking the whole vault.
    let v = Vault::open(&path, PW).unwrap();
    assert!(v.get_contact(&c.id).is_none());
    let q = v.quarantined_records();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, c.id);
    assert!(q[0].unreadable);
}

#[test]
fn swapped_records_detected() {
    // Copying one record's ciphertext onto another id must fail (AAD binding).
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "v");
    let a = v.upsert_contact(sample()).unwrap();
    let mut b = Contact::new();
    b.company = "B".into();
    let b = v.upsert_contact(b).unwrap();
    drop(v);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE records SET ciphertext = (SELECT ciphertext FROM records WHERE record_id = ?1) WHERE record_id = ?2",
            [&a.id, &b.id],
        )
        .unwrap();
    }
    let v = Vault::open(&path, PW).unwrap();
    assert!(
        v.get_contact(&b.id).is_none(),
        "swapped ciphertext must not load"
    );
    assert!(v.get_contact(&a.id).is_some());
    let q = v.quarantined_records();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, b.id);
}

#[test]
fn change_password() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut v) = create(&dir, "v");
    v.upsert_contact(sample()).unwrap();
    assert!(matches!(
        v.change_password("bad", "new password 1"),
        Err(Error::WrongPassword)
    ));
    v.change_password(PW, "new password 1").unwrap();
    drop(v);
    assert!(Vault::open(&path, PW).is_err());
    assert_eq!(
        Vault::open(&path, "new password 1")
            .unwrap()
            .contact_count(),
        1
    );
}

#[test]
fn scan_and_extract_replaces_only_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let (_p, mut v) = create(&dir, "v");
    let c = v.upsert_contact(sample()).unwrap();
    let scan = v.scan_notes(&c.id).unwrap();
    assert!(scan.flagged);
    let s = &scan.suggestions[0];
    assert_eq!(s.username, "ronnie42");
    assert_eq!(s.password, "PlainTextPw!42");
    let updated = v.extract_credential(&c.id, s).unwrap();
    assert_eq!(updated.credentials.len(), 2);
    assert_eq!(
        updated.note1, "MyGov login: ronnie42 password: [moved to Login: MyGov]",
        "only the password value is replaced"
    );
    assert_eq!(updated.note2, sample().note2, "other note untouched");
    assert!(!v.scan_notes(&c.id).unwrap().flagged);
    assert!(!v.search("", None)[0].flagged_notes);
    assert_eq!(v.search("", None)[0].login_count, 2);
}

#[test]
fn search_never_leaks_passwords() {
    let dir = tempfile::tempdir().unwrap();
    let (_p, mut v) = create(&dir, "v");
    v.upsert_contact(sample()).unwrap();
    assert!(v.search("VeryHiddenPass", None).is_empty());
    let hits = v.search("mygov", None);
    assert_eq!(hits.len(), 1);
    let snip = hits[0].snippet.as_deref().unwrap_or("").to_lowercase();
    assert!(snip.contains("mygov"));
    assert!(!snip.contains("plaintextpw"), "{snip}");
    for q in ["plaintext", "Pw!42"] {
        for h in v.search(q, None) {
            assert!(!h
                .snippet
                .unwrap_or_default()
                .to_lowercase()
                .contains("plaintextpw"));
        }
    }
    let json = serde_json::to_string(&v.search("", None)).unwrap();
    assert!(!json.contains("VeryHiddenPass") && !json.contains("PlainTextPw"));
}

#[test]
fn existing_file_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let (path, v) = create(&dir, "v");
    drop(v);
    assert!(matches!(
        Vault::create_with_kdf(&path, "x", PW, KdfParams::insecure_for_tests()),
        Err(Error::AlreadyExists(_))
    ));
}

#[test]
fn adopt_invite_refused_when_vault_has_already_synced() {
    use base64::Engine;
    use rcontact_core::sync::{parse_sync_invite, INVITE_PREFIX};
    let dir = tempfile::tempdir().unwrap();
    let mut v = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "A",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let code = format!(
        "{INVITE_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::json!({
                "v": 1, "url": "https://sync.example.com",
                "vault_id": "550e8400-e29b-41d4-a716-446655440000",
                "token": "tok-0123456789abcdef"
            })
            .to_string()
        )
    );
    let invite = parse_sync_invite(&code).unwrap();
    let id = v.vault_id().to_string();
    // A vault that has pulled from a server before (no stored config) is refused too.
    v.set_last_seq(5).unwrap();
    assert!(matches!(
        v.adopt_sync_invite(&invite, PW),
        Err(Error::Invalid(_))
    ));
    assert_eq!(v.vault_id(), id);
    assert!(v.sync_config().unwrap().is_none());
}

#[test]
fn rename_vault_persists_and_rejects_empty_names() {
    let dir = tempfile::tempdir().unwrap();
    let (p, mut v) = create(&dir, "Test Vault");
    assert_eq!(v.meta().name, "Test Vault");
    v.set_vault_name("  Office Phones  ").unwrap();
    assert_eq!(v.meta().name, "Office Phones");
    assert!(matches!(v.set_vault_name("   "), Err(Error::Invalid(_))));
    assert_eq!(v.meta().name, "Office Phones");
    drop(v);
    let v = Vault::open(&p, PW).unwrap();
    assert_eq!(v.meta().name, "Office Phones");
}
