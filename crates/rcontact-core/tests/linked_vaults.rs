//! Linked shared vaults: key wrapping, auto-unlock, combined list, and
//! single-source-of-truth edits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rcontact_core::crypto::KdfParams;
use rcontact_core::links::{
    self, combined_search, link_vault, unlock_linked, LinkProblem, VaultFiles,
};
use rcontact_core::model::{link_record_id, Contact};
use rcontact_core::vault::Vault;
use rcontact_core::Error;

const MAIN_PW: &str = "personal master pw";
const CO_PW: &str = "company master pw";

fn create(dir: &Path, file: &str, name: &str, pw: &str) -> (PathBuf, Vault) {
    let p = dir.join(file);
    let v = Vault::create_with_kdf(&p, name, pw, KdfParams::insecure_for_tests()).unwrap();
    (p, v)
}

fn contact(company: &str, last: &str, first: &str) -> Contact {
    let mut c = Contact::new();
    c.company = company.into();
    c.last_name = last.into();
    c.first_name = first.into();
    c
}

fn files_of(pairs: &[(&Vault, &Path)]) -> VaultFiles {
    pairs
        .iter()
        .map(|(v, p)| (v.vault_id().to_string(), (*p).to_path_buf()))
        .collect()
}

#[test]
fn wrap_unwrap_never_leaves_plaintext_key_and_auto_unlocks_with_main_password_only() {
    let dir = tempfile::tempdir().unwrap();
    let (main_path, mut main) = create(dir.path(), "personal.vault", "Personal", MAIN_PW);
    let (co_path, mut company) = create(dir.path(), "company.vault", "Company Vault", CO_PW);
    company
        .upsert_contact(contact("Acme", "Nguyen", "Alice"))
        .unwrap();
    let dek = company.export_data_key();
    let dek_b64 = rcontact_core::crypto::b64(&dek);
    drop(company);

    let files = {
        let mut m = HashMap::new();
        m.insert(Vault::peek_vault_id(&co_path).unwrap(), co_path.clone());
        m
    };
    let opened = link_vault(&mut main, &co_path, CO_PW, &files).unwrap();
    let co_id = opened.vault_id().to_string();
    drop(opened);

    // Wrapped key is not the raw data key, and the raw key is nowhere on disk.
    let link = main.link(&co_id).unwrap().clone();
    assert_ne!(link.wrapped_key, dek_b64);
    let raw_file = std::fs::read(&main_path).unwrap();
    assert!(
        !raw_file.windows(dek.len()).any(|w| w == dek.as_slice()),
        "raw linked data key must not appear in the main vault file"
    );
    let rec = main
        .raw_ciphertext(&link_record_id(&co_id))
        .unwrap()
        .expect("link record");
    assert!(!rec.windows(dek.len()).any(|w| w == dek.as_slice()));
    let unwrapped = main.unwrap_linked_key(&link).unwrap();
    assert_eq!(&unwrapped[..], &dek[..]);

    drop(main);

    // Re-open with only the main vault password: linked vault auto-unlocks.
    let main = Vault::open(&main_path, MAIN_PW).unwrap();
    let files = {
        let mut m = HashMap::new();
        m.insert(co_id.clone(), co_path.clone());
        m.insert(main.vault_id().to_string(), main_path.clone());
        m
    };
    let (linked, notices) = unlock_linked(&main, &files);
    assert!(notices.is_empty(), "{notices:?}");
    assert!(linked.contains_key(&co_id));
    let list = combined_search(&main, &linked, "", None);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].company, "Acme");
    assert!(list[0].linked);
    assert_eq!(list[0].vault_name, "Company Vault");
}

#[test]
fn missing_file_wrong_password_self_link_cycle_and_unlink_without_data_loss() {
    let dir = tempfile::tempdir().unwrap();
    let (main_path, mut main) = create(dir.path(), "personal.vault", "Personal", MAIN_PW);
    let (co_path, mut company) = create(dir.path(), "company.vault", "Company Vault", CO_PW);
    let saved = company
        .upsert_contact(contact("Acme", "Nguyen", "Alice"))
        .unwrap();
    let co_id = company.vault_id().to_string();
    drop(company);

    let mut files = HashMap::new();
    files.insert(co_id.clone(), co_path.clone());
    files.insert(main.vault_id().to_string(), main_path.clone());

    let err = link_vault(&mut main, &co_path, "wrong password!!", &files).unwrap_err();
    assert!(matches!(err, Error::WrongPassword));

    let err = link_vault(&mut main, &main_path, MAIN_PW, &files).unwrap_err();
    assert!(
        matches!(err, Error::Invalid(ref m) if m.contains("itself")),
        "{err}"
    );

    let opened = link_vault(&mut main, &co_path, CO_PW, &files).unwrap();
    drop(opened);

    // Missing file: main still opens, notice is clear.
    let missing = HashMap::new();
    let (linked, notices) = unlock_linked(&main, &missing);
    assert!(linked.is_empty());
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].problem, LinkProblem::MissingFile);
    assert!(notices[0].message.contains("Company Vault"));
    assert_eq!(main.contact_count(), 0);

    // Rotated / wrong key: replace the company file with a different vault.
    drop(main);
    let backup = dir.path().join("company.vault.bak");
    std::fs::rename(&co_path, &backup).unwrap();
    let (_p, other) = create(
        dir.path(),
        "company.vault",
        "Company Vault",
        "other password",
    );
    drop(other);
    let main = Vault::open(&main_path, MAIN_PW).unwrap();
    let (linked, notices) = unlock_linked(&main, &files);
    assert!(linked.is_empty());
    assert_eq!(notices[0].problem, LinkProblem::UnlockFailed);

    // Original company vault is untouched.
    let company = Vault::open(&backup, CO_PW).unwrap();
    assert!(company.get_contact(&saved.id).is_some());
}

#[test]
fn unlink_cycle_combined_move_edit_delete_create() {
    let dir = tempfile::tempdir().unwrap();
    let (main_path, mut main) = create(dir.path(), "personal.vault", "Personal", MAIN_PW);
    let (co_path, mut company) = create(dir.path(), "company.vault", "Company Vault", CO_PW);
    let (other_path, mut other) =
        create(dir.path(), "other.vault", "Other Vault", "other vault pw");

    main.upsert_contact(contact("Home Co", "Baker", "Bob"))
        .unwrap();
    let shared = company
        .upsert_contact(contact("Acme", "Nguyen", "Alice"))
        .unwrap();
    other
        .upsert_contact(contact("Other Co", "Chen", "Cara"))
        .unwrap();

    let files = files_of(&[
        (&main, &main_path),
        (&company, &co_path),
        (&other, &other_path),
    ]);
    drop(company);
    drop(other);

    let company = link_vault(&mut main, &co_path, CO_PW, &files).unwrap();
    let co_id = company.vault_id().to_string();

    // Cycle: link Other into Company, then try to link Personal from Other?
    // Personal is main. Link Other into Company, then from Personal try...
    // Direct cycle: open Company as if it were linking Personal.
    let err = {
        // Temporarily treat company as the vault doing the linking.
        let mut co = Vault::open(&co_path, CO_PW).unwrap();
        // Company linking Personal would cycle because Personal already links Company.
        // Walking Personal's links reaches Company.
        link_vault(&mut co, &main_path, MAIN_PW, &files).unwrap_err()
    };
    assert!(
        matches!(err, Error::Invalid(ref m) if m.contains("loop") || m.contains("itself")),
        "{err}"
    );

    let mut linked = HashMap::new();
    linked.insert(company.vault_id().to_string(), company);

    // Combined list sorted together.
    let list = combined_search(&main, &linked, "", None);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].company, "Acme");
    assert_eq!(list[1].company, "Home Co");
    let acme = list.iter().find(|c| c.company == "Acme").unwrap();
    assert!(acme.linked);
    assert_eq!(acme.vault_name, "Company Vault");
    let home = list.iter().find(|c| c.company == "Home Co").unwrap();
    assert!(!home.linked);

    // Search across vaults.
    let found = combined_search(&main, &linked, "nguyen", None);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].last_name, "Nguyen");
    let letter = combined_search(&main, &linked, "", Some("A"));
    assert_eq!(letter.len(), 1);

    // Direct edit in the linked vault does not duplicate into main.
    {
        let co = linked.get_mut(&co_id).unwrap();
        let mut c = co.get_contact(&shared.id).unwrap().clone();
        c.phone = "555-0100".into();
        co.upsert_contact(c).unwrap();
    }
    assert!(main.get_contact(&shared.id).is_none());
    assert_eq!(
        linked
            .values()
            .next()
            .unwrap()
            .get_contact(&shared.id)
            .unwrap()
            .phone,
        "555-0100"
    );

    // Create directly in the linked vault.
    let created = {
        let co = linked.get_mut(&co_id).unwrap();
        co.upsert_contact(contact("Acme", "Patel", "Priya"))
            .unwrap()
    };
    assert!(main.get_contact(&created.id).is_none());
    assert_eq!(combined_search(&main, &linked, "", None).len(), 3);

    // Move Bob from Personal into Company Vault: stays visible, lives in linked vault.
    let bob_id = main
        .contacts()
        .find(|c| c.last_name == "Baker")
        .unwrap()
        .id
        .clone();
    {
        let co = linked.get_mut(&co_id).unwrap();
        main.move_contact_to(&bob_id, co, false, false).unwrap();
    }
    assert!(main.get_contact(&bob_id).is_none());
    let list = combined_search(&main, &linked, "", None);
    let bob = list.iter().find(|c| c.last_name == "Baker").unwrap();
    assert!(bob.linked);
    assert_eq!(bob.vault_name, "Company Vault");
    assert_eq!(main.contact_count(), 0);

    // Delete Alice in the linked vault → that vault's trash, not main.
    {
        let co = linked.get_mut(&co_id).unwrap();
        co.trash_contact(&shared.id).unwrap();
        assert_eq!(co.trash_count(), 1);
    }
    assert_eq!(main.trash_count(), 0);
    assert!(combined_search(&main, &linked, "nguyen", None).is_empty());

    // Unlink: inline view gone, neither vault lost contacts.
    drop(linked);
    main.remove_link(&co_id).unwrap();
    let (linked, notices) = unlock_linked(&main, &files);
    assert!(linked.is_empty());
    assert!(notices.is_empty());
    assert!(main.links().is_empty());
    let company = Vault::open(&co_path, CO_PW).unwrap();
    assert!(company.get_contact(&created.id).is_some());
    assert!(company.contacts().any(|c| c.last_name == "Baker"));
    assert_eq!(company.trash_count(), 1);
    assert_eq!(main.contact_count(), 0);
}

#[test]
fn reenter_password_after_unlock_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (_main_path, mut main) = create(dir.path(), "personal.vault", "Personal", MAIN_PW);
    let (co_path, company) = create(dir.path(), "company.vault", "Company Vault", CO_PW);
    let co_id = company.vault_id().to_string();
    drop(company);
    let mut files = HashMap::new();
    files.insert(co_id.clone(), co_path.clone());
    drop(link_vault(&mut main, &co_path, CO_PW, &files).unwrap());

    // Damage the wrap so auto-unlock fails, then recover by re-entering the password.
    let mut link = main.link(&co_id).unwrap().clone();
    link.wrapped_key = rcontact_core::crypto::b64(&[0u8; 48]);
    main.put_link(link).unwrap();
    let (opened, notices) = unlock_linked(&main, &files);
    assert!(opened.is_empty());
    assert_eq!(notices[0].problem, LinkProblem::UnlockFailed);

    let recovered = links::relink_vault(&mut main, &co_path, CO_PW, &files).unwrap();
    assert_eq!(recovered.vault_id(), co_id);
    let (opened, notices) = unlock_linked(&main, &files);
    assert!(notices.is_empty());
    assert!(opened.contains_key(&co_id));
}
