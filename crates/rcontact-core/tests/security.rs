//! Security regression tests (audit fixes): file permissions, authenticated
//! tombstones, Argon2 parameter bounds and in-memory wiping.

use rcontact_core::crypto::{self, KdfParams};
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::sync::Envelope;
use rcontact_core::{Error, Vault};

const PW: &str = "correct horse battery";

fn create(dir: &tempfile::TempDir, name: &str) -> (std::path::PathBuf, Vault) {
    let p = dir.path().join(format!("{name}.vault"));
    let v = Vault::create_with_kdf(&p, name, PW, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

fn person(first: &str) -> Contact {
    let mut c = Contact::new();
    c.first_name = first.into();
    c.last_name = "Example".into();
    c.credentials.push(CredentialEntry::new(
        "Bank",
        "https://bank.example",
        "user",
        "S3cret!pw",
    ));
    c
}

/// A second device on the same vault (joined with the same key bundle) that
/// has already received everything `a` pushed so far.
fn second_device(dir: &tempfile::TempDir, a: &mut Vault) -> Vault {
    let p = dir.path().join("device-b.vault");
    let mut b = Vault::create_from_bundle(&p, a.key_bundle().clone(), PW).unwrap();
    let envs = a.pending_envelopes().unwrap();
    b.apply_remote(&envs).unwrap();
    a.mark_pushed(&envs).unwrap();
    b
}

#[cfg(unix)]
#[test]
fn vault_and_backup_files_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (path, v) = create(&dir, "Home");
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600, "new vault file");
    let backup = dir.path().join("backup.vault");
    v.backup_to(&backup).unwrap();
    assert_eq!(mode(&backup), 0o600, "backup file");
    drop(v);
    // An existing world-readable vault is tightened when it is opened.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    drop(Vault::open(&path, PW).unwrap());
    assert_eq!(mode(&path), 0o600, "re-opened vault");
}

#[test]
fn forged_tombstones_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut a) = create(&dir, "Home");
    let keep = a.upsert_contact(person("Keep")).unwrap();
    let other = a.upsert_contact(person("Other")).unwrap();
    let mut b = second_device(&dir, &mut a);
    assert!(b.get_contact(&keep.id).is_some());

    // 1. A server flipping `deleted` with no ciphertext.
    let forged_empty = Envelope {
        record_id: keep.id.clone(),
        device_id: "evil".into(),
        updated_at: i64::MAX / 2,
        deleted: true,
        ciphertext: String::new(),
    };
    // 2. A genuine tombstone for a *different* record replayed onto this one.
    a.delete_contact(&other.id).unwrap();
    let real_other = a
        .pending_envelopes()
        .unwrap()
        .into_iter()
        .find(|e| e.record_id == other.id && e.deleted)
        .unwrap();
    let replayed = Envelope {
        record_id: keep.id.clone(),
        ..real_other.clone()
    };
    // 3. A live record ciphertext dressed up as a deletion.
    let live_as_tombstone = Envelope {
        record_id: keep.id.clone(),
        deleted: true,
        ciphertext: crypto::b64(&[1u8; 64]),
        device_id: "evil".into(),
        updated_at: 1,
    };
    let rep = b
        .apply_remote(&[forged_empty, replayed, live_as_tombstone])
        .unwrap();
    assert_eq!(rep.rejected, 3);
    assert!(
        b.get_contact(&keep.id).is_some(),
        "forged delete must not wipe data"
    );

    // The genuine tombstone is accepted.
    let rep = b.apply_remote(&[real_other]).unwrap();
    assert_eq!(rep.rejected, 0);
    assert!(b.get_contact(&other.id).is_none());
    assert!(b.get_contact(&keep.id).is_some());
}

#[test]
fn legacy_empty_tombstones_are_sealed_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut a) = create(&dir, "Home");
    let c = a.upsert_contact(person("Gone")).unwrap();
    let mut b = second_device(&dir, &mut a);
    a.delete_contact(&c.id).unwrap();
    // Already pushed by the old build (no longer dirty).
    let pushed = a.pending_envelopes().unwrap();
    a.mark_pushed(&pushed).unwrap();
    assert!(a.pending_envelopes().unwrap().is_empty());
    drop(a);
    // Simulate a vault written by an older build: empty tombstone ciphertext.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE records SET ciphertext = x'' WHERE record_id = ?1",
            [&c.id],
        )
        .unwrap();
    }
    let a = Vault::open(&path, PW).unwrap();
    let env = a
        .pending_envelopes()
        .unwrap()
        .into_iter()
        .find(|e| e.record_id == c.id)
        .unwrap();
    assert!(env.deleted && !env.ciphertext.is_empty());
    let rep = b.apply_remote(&[env]).unwrap();
    assert_eq!(rep.rejected, 0);
    assert!(b.get_contact(&c.id).is_none());
}

#[test]
fn excessive_kdf_params_in_vault_file_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (path, v) = create(&dir, "Home");
    drop(v);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let json: String = conn
            .query_row("SELECT keybundle FROM header WHERE id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        let mut kb: serde_json::Value = serde_json::from_str(&json).unwrap();
        kb["kdf"]["m_cost"] = serde_json::json!(u32::MAX);
        conn.execute(
            "UPDATE header SET keybundle = ?1 WHERE id = 1",
            [kb.to_string()],
        )
        .unwrap();
    }
    let started = std::time::Instant::now();
    assert!(matches!(Vault::open(&path, PW), Err(Error::Kdf(_))));
    assert!(
        started.elapsed().as_secs() < 5,
        "must fail fast, not allocate 4 TiB"
    );
}
