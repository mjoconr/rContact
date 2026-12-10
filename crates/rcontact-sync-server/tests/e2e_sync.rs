//! End-to-end: two devices syncing one vault through a live in-process server.

use std::collections::BTreeMap;
use std::path::Path;

use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::sync::{join_vault, sync_vault, PushRequest, SyncClient};
use rcontact_core::vault::SyncConfig;
use rcontact_core::{Error, Vault};
use rcontact_sync_server::{open_db, serve, state, AuthConfig};

const PW: &str = "family master pw";
const TOKEN: &str = "test-token-0123456789abcdef";

async fn start_server(db: &Path, auth: AuthConfig) -> String {
    let conn = open_db(db).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, state(conn, auth)));
    format!("http://{addr}")
}

fn snapshot(v: &Vault) -> BTreeMap<String, Contact> {
    v.contacts().map(|c| (c.id.clone(), c.clone())).collect()
}

fn find(v: &Vault, pred: impl Fn(&Contact) -> bool) -> Vec<&Contact> {
    v.contacts().filter(|c| pred(c)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices_converge_zero_knowledge() {
    let dir = tempfile::tempdir().unwrap();
    let server_db = dir.path().join("server.sqlite");
    let url = start_server(&server_db, AuthConfig::default().with_global_token(TOKEN)).await;
    let cfg = SyncConfig {
        server_url: url.clone(),
        token: TOKEN.into(),
    };
    let client = SyncClient::from_config(&cfg).unwrap();
    assert!(client.health().await.unwrap());

    // ---------------- Device A (Windows PC) creates the vault
    let mut a = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "Home Contacts",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    a.set_sync_config(&cfg).unwrap();
    let mut ron = Contact::new();
    ron.first_name = "Rowan".into();
    ron.last_name = "Syncman".into();
    ron.phone = "08 1111 1111".into();
    ron.note1 = "MyGov password: NotePw#2020".into();
    ron.credentials.push(CredentialEntry::new(
        "Bank",
        "https://bank.example",
        "ron",
        "OriginalBankPw1",
    ));
    let ron = a.upsert_contact(ron).unwrap();
    let cred_id = ron.credentials[0].id.clone();
    let mut bunnings = Contact::new();
    bunnings.company = "Bunnings".into();
    bunnings.phone = "000".into();
    let bunnings = a.upsert_contact(bunnings).unwrap();
    let mut zulu = Contact::new();
    zulu.last_name = "Zulu".into();
    let zulu = a.upsert_contact(zulu).unwrap();

    let r = sync_vault(&mut a, &client).await.unwrap();
    assert_eq!(r.pushed, 5, "keyring + meta + 3 contacts");
    assert!(a.pending_envelopes().unwrap().is_empty());

    // ---------------- Device B (iPhone) joins with the master password
    let bad = join_vault(
        dir.path().join("bad.vault"),
        a.vault_id(),
        "wrong password",
        &cfg,
    )
    .await;
    assert!(matches!(bad, Err(Error::WrongPassword)));
    let (mut b, rb) = join_vault(dir.path().join("b.vault"), a.vault_id(), PW, &cfg)
        .await
        .unwrap();
    assert!(rb.pulled >= 4);
    assert_eq!(b.meta().name, "Home Contacts");
    assert_eq!(snapshot(&a), snapshot(&b));
    assert_ne!(a.device_id(), b.device_id());

    // ---------------- Offline edits on both devices
    // A: change Rowan's phone + bank password, change Bunnings phone, add a contact
    let mut ra = a.get_contact(&ron.id).unwrap().clone();
    ra.phone = "08 2222 2222".into();
    ra.credentials[0].password = "PcChangedPw2".into();
    a.upsert_contact(ra).unwrap();
    let mut ba = a.get_contact(&bunnings.id).unwrap().clone();
    ba.phone = "111".into();
    a.upsert_contact(ba).unwrap();
    let mut newc = Contact::new();
    newc.company = "New From PC".into();
    let newc = a.upsert_contact(newc).unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    // B: change Rowan's note2 + same bank password differently + new login,
    //    change Bunnings phone differently, delete Zulu
    let mut rbc = b.get_contact(&ron.id).unwrap().clone();
    rbc.note2 = "added on iPhone".into();
    rbc.credentials[0].password = "PhoneChangedPw3".into();
    rbc.credentials.push(CredentialEntry::new(
        "Netflix",
        "",
        "ron@example.invalid",
        "PhoneNewLoginPw4",
    ));
    b.upsert_contact(rbc).unwrap();
    let mut bb = b.get_contact(&bunnings.id).unwrap().clone();
    bb.phone = "222".into();
    b.upsert_contact(bb).unwrap();
    b.delete_contact(&zulu.id).unwrap();

    // ---------------- Sync both (A first, then B merges, then A catches up)
    sync_vault(&mut a, &client).await.unwrap();
    let rb = sync_vault(&mut b, &client).await.unwrap();
    assert!(rb.merged >= 2, "{rb:?}");
    assert!(rb.conflicts >= 2, "{rb:?}");
    assert_eq!(rb.conflict_copies, 1, "{rb:?}");
    sync_vault(&mut a, &client).await.unwrap();
    sync_vault(&mut b, &client).await.unwrap();
    assert!(a.pending_envelopes().unwrap().is_empty());
    assert!(b.pending_envelopes().unwrap().is_empty());

    // ---------------- Converged & nothing lost
    assert_eq!(snapshot(&a), snapshot(&b), "devices must converge exactly");
    for v in [&a, &b] {
        let r = v.get_contact(&ron.id).unwrap();
        assert_eq!(r.phone, "08 2222 2222", "PC field edit kept");
        assert_eq!(r.note2, "added on iPhone", "phone field edit kept");
        let pws: Vec<&str> = r.credentials.iter().map(|c| c.password.as_str()).collect();
        assert!(
            pws.contains(&"PcChangedPw2") && pws.contains(&"PhoneChangedPw3"),
            "both passwords kept: {pws:?}"
        );
        assert!(pws.contains(&"PhoneNewLoginPw4"));
        assert!(r.credentials.iter().any(|c| c.id == cred_id));
        assert!(v.get_contact(&newc.id).is_some());
        assert!(v.get_contact(&zulu.id).is_none(), "delete synced");
        let bun = v.get_contact(&bunnings.id).unwrap();
        assert_eq!(bun.phone, "222", "later edit wins");
        let copies = find(v, |c| {
            c.conflict_of.as_deref() == Some(bunnings.id.as_str())
        });
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].phone, "111", "loser preserved as conflict copy");
        assert!(copies[0].categories.iter().any(|c| c == "Sync conflict"));
    }

    // ---------------- Zero-knowledge: server storage holds only ciphertext
    let mut server_bytes = std::fs::read(&server_db).unwrap();
    if let Ok(wal) = std::fs::read(dir.path().join("server.sqlite-wal")) {
        server_bytes.extend(wal);
    }
    let hay = String::from_utf8_lossy(&server_bytes).to_lowercase();
    for needle in [
        "rowan",
        "syncman",
        "bunnings",
        "2222",
        "notepw",
        "originalbankpw",
        "pcchangedpw",
        "phonechangedpw",
        "phonenewloginpw",
        "netflix",
        "home contacts",
        "mygov",
        "iphone",
        "sync conflict",
        "bank.example",
    ] {
        assert!(!hay.contains(needle), "server stored plaintext '{needle}'");
    }
    // ...and what the API returns is opaque too
    let page = client.pull(a.vault_id(), 0).await.unwrap();
    let api = serde_json::to_string(&page).unwrap().to_lowercase();
    assert!(!api.contains("rowan") && !api.contains("pcchangedpw"));
    // compaction: one envelope per record
    let mut ids: Vec<_> = page
        .envelopes
        .iter()
        .map(|e| e.envelope.record_id.clone())
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);
}

#[tokio::test]
async fn auth_and_concurrency_checks() {
    let dir = tempfile::tempdir().unwrap();
    let url = start_server(
        &dir.path().join("s.sqlite"),
        AuthConfig::default().with_vault_token("vault-one", "vault-one-token-123456"),
    )
    .await;
    let http = reqwest::Client::new();
    assert_eq!(
        http.get(format!("{url}/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    // no token / wrong token / token for another vault
    assert_eq!(
        http.get(format!("{url}/v1/vaults/vault-one/pull?since=0"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{url}/v1/vaults/vault-one/pull"))
            .bearer_auth("wrong")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{url}/v1/vaults/vault-two/pull"))
            .bearer_auth("vault-one-token-123456")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        http.get(format!("{url}/v1/vaults/bad%20id/pull"))
            .bearer_auth("vault-one-token-123456")
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    let c = SyncClient::new(&url, "vault-one-token-123456").unwrap();
    assert!(c.pull("vault-one", 0).await.unwrap().envelopes.is_empty());
    assert!(matches!(
        SyncClient::new(&url, "nope")
            .unwrap()
            .pull("vault-one", 0)
            .await,
        Err(Error::Sync(_))
    ));

    // optimistic concurrency: second push with stale base_seq → 409
    let env = |ct: &str| rcontact_core::sync::Envelope {
        record_id: "rec-1".into(),
        device_id: "dev-1".into(),
        updated_at: 1,
        deleted: false,
        ciphertext: ct.into(),
    };
    let push = |req: PushRequest| {
        http.post(format!("{url}/v1/vaults/vault-one/push"))
            .bearer_auth("vault-one-token-123456")
            .json(&req)
            .send()
    };
    let r = push(PushRequest {
        base_seq: 0,
        envelopes: vec![env("AAAA")],
    })
    .await
    .unwrap();
    assert_eq!(r.status(), 200);
    let r = push(PushRequest {
        base_seq: 0,
        envelopes: vec![env("BBBB")],
    })
    .await
    .unwrap();
    assert_eq!(r.status(), 409);
    let latest = c.pull("vault-one", 0).await.unwrap().latest_seq;
    let r = push(PushRequest {
        base_seq: latest,
        envelopes: vec![env("BBBB")],
    })
    .await
    .unwrap();
    assert_eq!(r.status(), 200);
    // invalid base64 rejected
    let r = push(PushRequest {
        base_seq: 99,
        envelopes: vec![env("not base64!!")],
    })
    .await
    .unwrap();
    assert_eq!(r.status(), 400);
    let page = c.pull("vault-one", 0).await.unwrap();
    assert_eq!(page.envelopes.len(), 1, "older versions compacted");
    assert_eq!(page.envelopes[0].envelope.ciphertext, "BBBB");
}

#[test]
fn token_spec_parsing() {
    assert!(AuthConfig::default().parse_vault_tokens("a=short").is_err());
    assert!(AuthConfig::default()
        .parse_vault_tokens("noequals")
        .is_err());
    let a = AuthConfig::default()
        .parse_vault_tokens("v1=0123456789abcdef, v2=fedcba9876543210")
        .unwrap();
    assert!(!a.is_empty());
}

#[tokio::test]
async fn request_limits_and_db_permissions() {
    use rcontact_sync_server::{MAX_BODY, MAX_CIPHERTEXT, MAX_ENVELOPES_PER_PUSH};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("s.sqlite");
    let url = start_server(&db, AuthConfig::default().with_global_token(TOKEN)).await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "server database must be owner-only");
    }
    let http = reqwest::Client::new();
    let push_url = format!("{url}/v1/vaults/vault-x/push");
    let env = |ct: String| rcontact_core::sync::Envelope {
        record_id: "rec-1".into(),
        device_id: "dev-1".into(),
        updated_at: 1,
        deleted: false,
        ciphertext: ct,
    };
    use base64::Engine;
    let b64 = |n: usize| base64::engine::general_purpose::STANDARD.encode(vec![0u8; n]);

    // One record over MAX_CIPHERTEXT → 413.
    let r = http
        .post(&push_url)
        .bearer_auth(TOKEN)
        .json(&PushRequest {
            base_seq: 0,
            envelopes: vec![env(b64(MAX_CIPHERTEXT + 1))],
        })
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 413);

    // Too many envelopes → 413.
    let many = (0..=MAX_ENVELOPES_PER_PUSH)
        .map(|_| env("AA==".into()))
        .collect();
    let r = http
        .post(&push_url)
        .bearer_auth(TOKEN)
        .json(&PushRequest {
            base_seq: 0,
            envelopes: many,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 413);

    // Whole body over MAX_BODY → rejected by the body limit before parsing.
    let huge = vec![b' '; MAX_BODY + 1];
    let r = http
        .post(&push_url)
        .bearer_auth(TOKEN)
        .header("content-type", "application/json")
        .body(huge)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 413);

    // Errors never leak internals: only the fixed JSON message.
    let r = http
        .get(format!("{url}/v1/vaults/{}/pull", "a".repeat(200)))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let body = r.text().await.unwrap();
    assert!(!body.contains("sqlite") && !body.contains('/'), "{body}");

    // A negative `since` is treated as 0, not an error.
    let r = http
        .get(format!("{url}/v1/vaults/vault-x/pull?since=-5"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

/// Brand-new phone: the only inputs are the scanned setup code and the master
/// password — no URL / vault id / token typing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_device_onboards_from_pairing_code() {
    use rcontact_core::pairing::PairingPayload;

    let dir = tempfile::tempdir().unwrap();
    let url = start_server(
        &dir.path().join("server.sqlite"),
        AuthConfig::default().with_global_token(TOKEN),
    )
    .await;
    let cfg = SyncConfig {
        server_url: url,
        token: TOKEN.into(),
    };

    // Desktop: has the vault, syncs it, shows the QR code.
    let mut a = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "Family",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    a.set_sync_config(&cfg).unwrap();
    let mut c = Contact::new();
    c.first_name = "Pia".into();
    c.last_name = "Pairing".into();
    a.upsert_contact(c).unwrap();
    sync_vault(&mut a, &SyncClient::from_config(&cfg).unwrap())
        .await
        .unwrap();
    let code = PairingPayload::new(&cfg.server_url, a.vault_id(), &a.meta().name, &cfg.token)
        .unwrap()
        .to_uri();
    assert!(
        !code.contains(PW),
        "the master password is never in the code"
    );

    // iPhone: parse the scanned code, then join with the master password.
    let p = PairingPayload::parse(&code).unwrap();
    assert_eq!(p.vault_id, a.vault_id());
    assert_eq!(p.vault_name, "Family");
    let b_cfg = SyncConfig {
        server_url: p.server_url.clone(),
        token: p.token.clone(),
    };
    let b_path = dir.path().join("b.vault");
    let wrong = join_vault(&b_path, &p.vault_id, "not the password", &b_cfg).await;
    assert!(matches!(wrong, Err(Error::WrongPassword)), "{wrong:?}");
    assert!(
        !b_path.exists(),
        "no half-made vault after a wrong password"
    );
    let (b, report) = join_vault(&b_path, &p.vault_id, PW, &b_cfg).await.unwrap();
    assert!(report.pulled >= 2, "key bundle, vault meta and the contact");
    assert_eq!(b.vault_id(), a.vault_id());
    assert_eq!(snapshot(&a), snapshot(&b));
    assert!(
        b.sync_config().unwrap().is_some(),
        "sync is configured on the phone"
    );

    // A code with the wrong token is refused by the server and leaves nothing behind.
    let bad = SyncConfig {
        token: "wrong-token-0123456789".into(),
        ..b_cfg
    };
    let c_path = dir.path().join("c.vault");
    assert!(join_vault(&c_path, &p.vault_id, PW, &bad).await.is_err());
    assert!(!c_path.exists());
}
