//! METZPHO v800 importer tests using a fully synthetic database (no real data).

use std::path::Path;
use std::process::Command;

use rcontact_core::{crypto::KdfParams, Vault};
use rcontact_import::*;

const MAIN: &str = r#"contactid,created,createdby,modified,modifiedby,salutation,prefix,firstname,middlename,lastname,suffix,title,company,department,street,city,state,zip,country,phone,phoneext,phonetype,fax,email,emailtype,emailflags,flags,custom1,custom2,custom3,custom4,note1,note2,rownum
1.0,2001-02-03 10:00:00,ADMIN,2019-05-06 11:00:00,ADMIN,Mr,,Rowan,J,Testerson,,Owner,,,1 Fake Street,Adelaide,SA,5000,Australia,08 8000 0001,12,10,08 8000 0002,ron@example.invalid,20,0,0,c1val,c2val,,,"MyGov
login: ronfake
password: FakePassw0rd!",Second note here,1
2,2002-01-01 09:00:00,ADMIN,2002-01-01 09:00:00,ADMIN,,,,,,,,PayPal,,,,,,,,,,,,,0,0,,,,,"user: paypal@example.invalid pass: Zz9!fakepw",,2
3.0,2003-01-01 09:00:00,ADMIN,2003-01-01 09:00:00,ADMIN,,,Alice,,Zeta,,,"Acme, ""Quoted"" Co",Sales,,,,,,,,,,,,0,0,,,,,"Just a normal note, call after 5pm",,3
"#;

const METATABLE: &str = "metatableid,metagroup,metaname
1,1000,Family
2,1000,Banking
10,1001,Office
11,1001,Home
12,1001,Mobile
13,1001,Email
14,1001,WWW Page
20,1002,Internet
21,1002,AOL
30,1003,Home
31,1003,Postal Address
32,1003,Main
40,1004,Birthday
50,2032,Web Site
";

const METAVALUES: &str = "contactid,fieldgroup,metatableid,subfield,metaflags,metavalue
1,1000,1,0,0,
1.0,1000,2,0,0,
1,1001,12,0,0,0400 000 001
1,1001,11,0,0,08 8000 0003
1,1001,11,2024,0,0 77
1,1001,10,0,0,088000-0001
1,1001,13,0,0,alt@example.invalid
1,1001,14,0,0,www.ron.example
1,1002,20,0,0,ron2@example.invalid
1,1003,30,3007,0,2 Home Road
1,1003,30,3001,0,Gawler
1,1003,30,3006,0,SA
1,1003,30,3011,0,5118
1,1003,30,3003,0,Australia
1,1003,31,3007,0,PO Box 1
1,1003,32,3007,0,1 fake street
1,1003,32,3001,0,Adelaide
1,1003,32,3006,0,SA
1,1003,32,3011,0,5000
1,1003,32,3003,0,Australia
1,1004,40,0,0,1960-01-01
1,2032,50,0,0,https://fabrikam.example
2,1000,2,0,0,
2,9999,99,0,0,mystery value
77,1001,12,0,0,orphan
";

const CONTACTS: &str =
    "contactid,contactby,scheduled,completed,contacttype,duration,contactflags,contactnotes
1,ADMIN,2020-01-01 10:00:00,2020-01-01 10:05:00,Call,5,0,Rang about wool
1,ADMIN,2020-02-01 10:00:00,,Meeting,30,1,Lunch
";

const STATUS: &str =
    "signature,version,description,securityid,statusflags,custom1,custom2,custom3,custom4
METZPHO,800,Test phone book,0,0,Account No,Birthday Gift,,
";

fn write_fixture(dir: &Path) {
    std::fs::write(dir.join("main.csv"), MAIN).unwrap();
    std::fs::write(dir.join("MetaTable.csv"), METATABLE).unwrap(); // case-insensitive
    std::fs::write(dir.join("metavalues.csv"), METAVALUES).unwrap();
    std::fs::write(dir.join("contacts.csv"), CONTACTS).unwrap();
    std::fs::write(dir.join("status.csv"), STATUS).unwrap();
}

fn fixture() -> (tempfile::TempDir, RawTables) {
    let dir = tempfile::tempdir().unwrap();
    write_fixture(dir.path());
    let raw = read_csv_dir(dir.path()).unwrap();
    (dir, raw)
}

#[test]
fn reads_all_tables() {
    let (_d, raw) = fixture();
    assert_eq!(raw.main.len(), 3);
    assert_eq!(raw.metatable.len(), 14);
    assert_eq!(raw.metavalues.len(), 25);
    assert_eq!(raw.contacts.len(), 2);
    assert_eq!(raw.status.len(), 1);
    assert!(
        raw.main[0]["note1"].contains('\n'),
        "multi-line memo preserved"
    );
}

#[test]
fn converts_every_group() {
    let (_d, raw) = fixture();
    let r = convert(&raw, "TESTBOOK", false).unwrap();
    assert_eq!(
        r.meta.custom_labels,
        vec!["Account No", "Birthday Gift", "Custom3", "Custom4"]
    );
    assert_eq!(r.meta.description, "Test phone book");
    let s = &r.stats;
    assert_eq!(
        (s.signature.as_str(), s.version.as_str()),
        ("METZPHO", "800")
    );
    assert_eq!(s.contacts, 3);
    assert_eq!(s.categories, 2);
    assert_eq!(s.call_log_entries, 2);
    assert_eq!(s.orphaned_rows, 1);
    assert_eq!(s.flagged_notes, 2);
    assert_eq!(
        s.duplicates_skipped, 2,
        "primary phone + primary address repeats"
    );

    let ron = r.contacts.iter().find(|c| c.first_name == "Rowan").unwrap();
    assert_eq!(ron.legacy_id, Some(1.0));
    assert_eq!(ron.row_num, Some(1));
    assert_eq!(ron.last_name, "Testerson");
    assert_eq!(ron.address.street, "1 Fake Street");
    assert_eq!(ron.address.zip, "5000");
    assert_eq!(ron.phone, "08 8000 0001");
    assert_eq!(ron.phone_ext, "12");
    assert_eq!(ron.phone_type, "Office"); // phonetype 10 → metatable label
    assert_eq!(ron.email_type, "Internet");
    assert_eq!(ron.custom[0], "c1val");
    assert_eq!(ron.categories, vec!["Family", "Banking"]); // 1000, "1.0" id matched
    assert!(ron
        .phones
        .iter()
        .any(|p| p.label == "Mobile" && p.value == "0400 000 001"));
    let home_phone = ron.phones.iter().find(|p| p.label == "Home").unwrap();
    assert_eq!(home_phone.value, "08 8000 0003");
    assert_eq!(
        home_phone.ext, "0 77",
        "1001 subfield 2024 → extension of the same (contact, metatableid)"
    );
    assert!(
        !ron.phones
            .iter()
            .any(|p| norm_digits(&p.value) == "0880000001"),
        "dynamic Office phone repeating main.phone (+ext 12) must be dropped"
    );
    assert!(ron
        .emails
        .iter()
        .any(|e| e.label == "Email" && e.value == "alt@example.invalid")); // 1001 "Email" label
    assert!(ron
        .emails
        .iter()
        .any(|e| e.label == "Internet" && e.value == "ron2@example.invalid"));
    assert!(ron.websites.iter().any(|w| w.value == "www.ron.example"));
    assert!(ron
        .websites
        .iter()
        .any(|w| w.label == "Web Site" && w.value == "https://fabrikam.example"));
    assert_eq!(ron.dates[0].label, "Birthday");
    assert_eq!(ron.dates[0].value, "1960-01-01");
    let home = ron.addresses.iter().find(|a| a.label == "Home").unwrap();
    assert_eq!(
        (
            home.street.as_str(),
            home.city.as_str(),
            home.state.as_str(),
            home.zip.as_str(),
            home.country.as_str()
        ),
        ("2 Home Road", "Gawler", "SA", "5118", "Australia")
    );
    assert!(ron
        .addresses
        .iter()
        .any(|a| a.label == "Postal Address" && a.street == "PO Box 1"));
    assert!(
        !ron.addresses
            .iter()
            .any(|a| a.street.eq_ignore_ascii_case("1 fake street")),
        "dynamic Main address repeating the primary address must be dropped"
    );
    assert_eq!(ron.addresses.len(), 2);
    assert_eq!(ron.call_log.len(), 2);
    assert_eq!(ron.call_log[0].notes, "Rang about wool");
    assert_eq!(ron.call_log[1].flags, 1);
    assert!(ron.note1.contains("FakePassw0rd!"), "note imported intact");
    assert_eq!(ron.note2, "Second note here");

    let pp = r.contacts.iter().find(|c| c.company == "PayPal").unwrap();
    assert_eq!(pp.categories, vec!["Banking"]);
    assert_eq!(pp.extra_fields[0].value, "mystery value");
    let acme = r.contacts.iter().find(|c| c.last_name == "Zeta").unwrap();
    assert_eq!(acme.company, "Acme, \"Quoted\" Co");

    // deterministic ids
    let r2 = convert(&raw, "TESTBOOK", false).unwrap();
    assert_eq!(r.contacts[0].id, r2.contacts[0].id);
}

#[test]
fn signature_checked() {
    let (_d, mut raw) = fixture();
    raw.status[0].insert("signature".into(), "OTHERAPP".into());
    assert!(matches!(
        convert(&raw, "x", false),
        Err(ImportError::WrongSignature { .. })
    ));
    assert!(convert(&raw, "x", true).is_ok());
}

#[test]
fn import_into_encrypted_vault() {
    let (d, raw) = fixture();
    let r = convert(&raw, "TESTBOOK", false).unwrap();
    let path = d.path().join("test.vault");
    let mut v = Vault::create_with_kdf(
        &path,
        "tmp",
        "test password 1",
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let stats = import_into_vault(&mut v, r, Some("Home Contacts")).unwrap();
    assert_eq!(stats.contacts, 3);
    assert_eq!(v.meta().name, "Home Contacts");
    assert_eq!(v.meta().custom_labels[0], "Account No");
    let flagged: Vec<_> = v
        .search("", None)
        .into_iter()
        .filter(|s| s.flagged_notes)
        .collect();
    assert_eq!(flagged.len(), 2);
    assert_eq!(v.search("", Some("T"))[0].first_name, "Rowan");
    assert_eq!(v.search("gawler", None).len(), 1);
    drop(v);
    let bytes = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).to_lowercase();
    for needle in [
        "testerson",
        "fakepassw0rd",
        "banking",
        "gawler",
        "paypal",
        "account no",
    ] {
        assert!(!bytes.contains(needle), "{needle} leaked to disk");
    }
}

#[test]
fn inspect_is_structure_only() {
    let (_d, raw) = fixture();
    let out = inspect(&raw);
    assert!(out.contains("metavalues"));
    assert!(out.contains("fieldgroup 1003  subfield 3007"));
    assert!(out.contains("fieldgroup 1001  subfield 2024"));
    for secret in ["Testerson", "FakePassw0rd", "Banking", "Family", "Gawler"] {
        assert!(!out.contains(secret));
    }
}

fn run_cli(args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rcontact-import"));
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn assert_no_secrets(out: &std::process::Output) {
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for secret in [
        "FakePassw0rd",
        "Zz9!fakepw",
        "ronfake",
        "Testerson",
        "Rowan",
        "Banking",
        "test password 1",
    ] {
        assert!(
            !all.contains(secret),
            "CLI output leaked '{secret}':\n{all}"
        );
    }
}

#[test]
fn cli_csv_dir_never_prints_secrets() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("export");
    std::fs::create_dir(&src).unwrap();
    write_fixture(&src);
    let vault = d.path().join("out.vault");
    let out = run_cli(
        &[
            "--csv-dir",
            src.to_str().unwrap(),
            "--vault",
            vault.to_str().unwrap(),
            "--name",
            "Test",
            "--insecure-fast-kdf",
        ],
        &[("RCONTACT_VAULT_PASSWORD", "test password 1")],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("contacts          3"));
    assert!(stdout.contains("notes flagged as containing passwords: 2"));
    assert_no_secrets(&out);
    let v = Vault::open(&vault, "test password 1").unwrap();
    assert_eq!(v.contact_count(), 3);
    // refuses to overwrite
    let again = run_cli(
        &[
            "--csv-dir",
            src.to_str().unwrap(),
            "--vault",
            vault.to_str().unwrap(),
            "--insecure-fast-kdf",
        ],
        &[("RCONTACT_VAULT_PASSWORD", "test password 1")],
    );
    assert!(!again.status.success());
}

/// Reads a real Jet 4 `.mdb` (from the Apache-2.0 Jackcess test data, via the
/// jetdb project) with the built-in pure-Rust reader: no `mdb-export` needed.
/// The sample is not a METZ database, so the import must fail cleanly with
/// "missing required table", which proves the file itself was read.
#[test]
fn read_mdb_uses_builtin_reader_without_mdb_export() {
    let mdb = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jet4-sample.mdb");
    let err = read_mdb(&mdb).unwrap_err();
    assert!(
        matches!(err, ImportError::MissingTable(ref t) if t == "main"),
        "unexpected error: {err}"
    );

    let d = tempfile::tempdir().unwrap();
    let vault = d.path().join("sample.vault");
    let out = run_cli(
        &[
            "--mdb",
            mdb.to_str().unwrap(),
            "--vault",
            vault.to_str().unwrap(),
            "--insecure-fast-kdf",
        ],
        &[("RCONTACT_VAULT_PASSWORD", "test password 1")],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("missing required table `main`"), "{stderr}");
    assert!(!vault.exists());
}

#[test]
fn invalid_mdb_file_is_clean_error() {
    let d = tempfile::tempdir().unwrap();
    let mdb = d.path().join("Home.MDB");
    std::fs::write(&mdb, b"not an access database").unwrap();
    let err = read_mdb(&mdb).unwrap_err();
    assert!(
        matches!(err, ImportError::MdbOpen(_)),
        "unexpected error: {err}"
    );
}

/// A missing file must be reported cleanly.
#[test]
fn missing_mdb_file_is_clean_error() {
    let out = run_cli(&["--mdb", "/nonexistent/x.MDB", "--inspect"], &[]);
    assert!(!out.status.success());
}

fn norm_digits(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn tables(main: &str, metavalues: &str) -> RawTables {
    RawTables {
        main: parse_csv(main.as_bytes()).unwrap(),
        metatable: parse_csv(METATABLE.as_bytes()).unwrap(),
        metavalues: parse_csv(metavalues.as_bytes()).unwrap(),
        contacts: vec![],
        status: parse_csv(STATUS.as_bytes()).unwrap(),
    }
}

#[test]
fn real_address_subfield_codes_and_extension_ordering() {
    let main = "contactid,street,city,state,zip,country,phone,phoneext\n5,Primary Rd,Perth,WA,6000,Australia,9333 1111,\n";
    let mv = "contactid,fieldgroup,metatableid,subfield,metaflags,metavalue\n\
5,1001,10,2024,0,55\n\
5,1001,10,0,0,9444 2222\n\
5,1003,31,3003,0,Australia\n\
5,1003,31,3001,0,Fremantle\n\
5,1003,31,3011,0,6160\n\
5,1003,31,3007,0,\"Unit 2\n9 Dock St\"\n\
5,1003,31,3006,0,WA\n\
5,1003,31,3999,0,odd part\n";
    let r = convert(&tables(main, mv), "T", false).unwrap();
    let c = &r.contacts[0];
    assert_eq!(c.phones.len(), 1);
    assert_eq!(c.phones[0].value, "9444 2222");
    assert_eq!(
        c.phones[0].ext, "55",
        "extension row before number row still attaches"
    );
    assert_eq!(c.addresses.len(), 1);
    let a = &c.addresses[0];
    assert_eq!(a.label, "Postal Address");
    assert_eq!(
        (
            a.street.as_str(),
            a.city.as_str(),
            a.state.as_str(),
            a.zip.as_str(),
            a.country.as_str()
        ),
        ("Unit 2\n9 Dock St", "Fremantle", "WA", "6160", "Australia")
    );
    assert!(c
        .extra_fields
        .iter()
        .any(|x| x.label.contains("subfield 3999") && x.value == "odd part"));
}

#[test]
fn same_number_different_extension_is_not_a_duplicate() {
    let main = "contactid,phone,phoneext\n5,9333 1111,10\n";
    let mv = "contactid,fieldgroup,metatableid,subfield,metaflags,metavalue\n\
5,1001,10,0,0,9333 1111\n\
5,1001,10,2024,0,20\n\
5,1001,12,0,0,(9) 333-1111\n\
5,1001,12,2024,0,10\n";
    let r = convert(&tables(main, mv), "T", false).unwrap();
    let c = &r.contacts[0];
    assert_eq!(c.phones.len(), 1, "{:?}", c.phones);
    assert_eq!(
        (c.phones[0].label.as_str(), c.phones[0].ext.as_str()),
        ("Office", "20")
    );
    assert_eq!(
        r.stats.duplicates_skipped, 1,
        "Mobile entry equals primary number+ext (formatting ignored)"
    );
}

#[test]
fn leading_and_embedded_nul_characters_are_stripped() {
    let main = "contactid,firstname,lastname,city,note1\n".to_string()
        + "1,\0Alice,\0Smith\0,\0\0,\0secret note\n"
        + "2,Bob\0,Jones,Ade\0laide,\0\n";
    let raw = tables(&main, "");
    let res = convert(&raw, "nul", false).unwrap();
    assert_eq!(res.contacts.len(), 2);
    let a = &res.contacts[0];
    assert_eq!(a.first_name, "Alice");
    assert_eq!(a.last_name, "Smith");
    assert_eq!(a.address.city, "");
    assert!(a.note1.contains("secret note"), "{:?}", a.note1);
    let b = &res.contacts[1];
    assert_eq!(b.first_name, "Bob");
    assert_eq!(b.address.city, "Adelaide");
    for c in &res.contacts {
        let json = serde_json::to_string(c).unwrap();
        assert!(!json.contains('\0'));
    }
}
