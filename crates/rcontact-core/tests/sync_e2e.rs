//! End-to-end: two devices syncing one vault through a tiny in-process mock of
//! the sync server protocol (`rvault-sync-server`, see
//! <https://github.com/mjoconr/rVaultSync>). The real server and its own tests
//! live in that repository; this mock only speaks enough of the wire protocol
//! (`GET /health`, `GET /v1/vaults/{id}/pull`, `POST /v1/vaults/{id}/push`,
//! per-vault Bearer tokens, optimistic concurrency, compaction) to exercise the
//! client in `rcontact_core::sync` over real HTTP.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use base64::Engine;
use rcontact_core::crypto::KdfParams;
use rcontact_core::model::{Contact, CredentialEntry};
use rcontact_core::sync::{
    join_vault, sync_vault, Envelope, PushRequest, StoredEnvelope, SyncClient,
};
use rcontact_core::vault::SyncConfig;
use rcontact_core::{Error, Vault};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PW: &str = "family master pw";
const TOKEN: &str = "test-token-0123456789abcdef";
const PAGE_LEN: usize = 500;

#[derive(Default)]
struct MockAuth {
    global: Option<String>,
    vaults: HashMap<String, String>,
}

impl MockAuth {
    fn with_global_token(token: &str) -> Self {
        Self {
            global: Some(token.into()),
            ..Self::default()
        }
    }
    fn with_vault_token(vault: &str, token: &str) -> Self {
        let mut a = Self::default();
        a.vaults.insert(vault.into(), token.into());
        a
    }
    fn allows(&self, vault: &str, token: &str) -> bool {
        !token.is_empty()
            && (self.global.as_deref() == Some(token)
                || self.vaults.get(vault).map(String::as_str) == Some(token))
    }
}

#[derive(Default)]
struct MockDb {
    next_seq: i64,
    /// vault id → stored rows, ascending seq, one (latest) row per record.
    vaults: HashMap<String, Vec<StoredEnvelope>>,
    /// Everything the mock ever received, for the zero-knowledge check.
    received: Vec<u8>,
}

type Shared = Arc<(MockAuth, Mutex<MockDb>)>;

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json_response(status: u16, body: serde_json::Value) -> (u16, String) {
    (status, body.to_string())
}

fn error(status: u16, msg: &str, latest: Option<i64>) -> (u16, String) {
    json_response(
        status,
        serde_json::json!({"error": msg, "latest_seq": latest}),
    )
}

fn handle(
    shared: &Shared,
    method: &str,
    target: &str,
    auth: Option<&str>,
    body: &[u8],
) -> (u16, String) {
    let (auth_cfg, db) = (&shared.0, &shared.1);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method == "GET" && path == "/health" {
        return json_response(200, serde_json::json!({"status": "ok", "service": "mock"}));
    }
    let Some(rest) = path.strip_prefix("/v1/vaults/") else {
        return error(404, "not found", None);
    };
    let Some((vault_raw, action)) = rest.rsplit_once('/') else {
        return error(404, "not found", None);
    };
    let vault = percent_decode(vault_raw);
    if !valid_id(&vault) {
        return error(400, "invalid vault id", None);
    }
    let token = auth.and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
    if !auth_cfg.allows(&vault, token) {
        return error(401, "unauthorized", None);
    }
    let mut db = db.lock().unwrap();
    let latest = |db: &MockDb| {
        db.vaults
            .get(&vault)
            .and_then(|rows| rows.iter().map(|r| r.seq).max())
            .unwrap_or(0)
    };
    match (method, action) {
        ("GET", "pull") => {
            let since = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("since="))
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0);
            let mut rows: Vec<StoredEnvelope> = db
                .vaults
                .get(&vault)
                .map(|rows| rows.iter().filter(|r| r.seq > since).cloned().collect())
                .unwrap_or_default();
            rows.sort_by_key(|r| r.seq);
            let has_more = rows.len() > PAGE_LEN;
            rows.truncate(PAGE_LEN);
            let latest_seq = latest(&db);
            json_response(
                200,
                serde_json::json!({"envelopes": rows, "latest_seq": latest_seq, "has_more": has_more}),
            )
        }
        ("POST", "push") => {
            db.received.extend_from_slice(body);
            let Ok(req) = serde_json::from_slice::<PushRequest>(body) else {
                return error(400, "invalid json", None);
            };
            for e in &req.envelopes {
                if !valid_id(&e.record_id) || !valid_id(&e.device_id) {
                    return error(400, "invalid record or device id", None);
                }
                if base64::engine::general_purpose::STANDARD
                    .decode(&e.ciphertext)
                    .is_err()
                {
                    return error(400, "ciphertext must be base64", None);
                }
            }
            let conflict = db.vaults.get(&vault).is_some_and(|rows| {
                req.envelopes.iter().any(|e| {
                    rows.iter()
                        .any(|r| r.envelope.record_id == e.record_id && r.seq > req.base_seq)
                })
            });
            if conflict {
                let l = latest(&db);
                return error(409, "record changed on server; pull and retry", Some(l));
            }
            for e in req.envelopes.iter() {
                db.next_seq += 1;
                let seq = db.next_seq;
                let rows = db.vaults.entry(vault.clone()).or_default();
                rows.retain(|r| r.envelope.record_id != e.record_id);
                rows.push(StoredEnvelope {
                    seq,
                    envelope: e.clone(),
                });
            }
            let l = latest(&db);
            json_response(
                200,
                serde_json::json!({"accepted": req.envelopes.len(), "latest_seq": l}),
            )
        }
        _ => error(404, "not found", None),
    }
}

async fn serve_conn(mut sock: tokio::net::TcpStream, shared: Shared) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 16384];
    // Read one request (headers + Content-Length body).
    let head_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        match sock.read(&mut tmp).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut req_line = lines.next().unwrap_or("").split(' ');
    let method = req_line.next().unwrap_or("").to_string();
    let target = req_line.next().unwrap_or("").to_string();
    let mut len = 0usize;
    let mut auth = None;
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        if k.eq_ignore_ascii_case("content-length") {
            len = v.trim().parse().unwrap_or(0);
        } else if k.eq_ignore_ascii_case("authorization") {
            auth = Some(v.trim().to_string());
        }
    }
    while buf.len() < head_end + len {
        match sock.read(&mut tmp).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    }
    let body = buf[head_end..head_end + len].to_vec();
    buf.drain(..head_end + len);
    let (status, out) = handle(&shared, &method, &target, auth.as_deref(), &body);
    let resp = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
        out.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

struct MockServer {
    url: String,
    shared: Shared,
}

impl MockServer {
    /// Raw bytes of everything clients pushed (for the zero-knowledge check).
    fn received_bytes(&self) -> Vec<u8> {
        let db = self.shared.1.lock().unwrap();
        let mut out = db.received.clone();
        for rows in db.vaults.values() {
            out.extend(serde_json::to_vec(rows).unwrap());
        }
        out
    }
}

async fn start_server(auth: MockAuth) -> MockServer {
    let shared: Shared = Arc::new((auth, Mutex::new(MockDb::default())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s = Arc::clone(&shared);
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(serve_conn(sock, Arc::clone(&s)));
        }
    });
    MockServer {
        url: format!("http://{addr}"),
        shared,
    }
}

impl MockServer {
    /// Store an envelope the clients can't authenticate (as a buggy or
    /// malicious server, or a device on a different key, might), returning
    /// its seq.
    fn inject_garbage(&self, vault: &str, record_id: &str) -> i64 {
        let mut db = self.shared.1.lock().unwrap();
        db.next_seq += 1;
        let seq = db.next_seq;
        let rows = db.vaults.entry(vault.to_string()).or_default();
        rows.retain(|r| r.envelope.record_id != record_id);
        rows.push(StoredEnvelope {
            seq,
            envelope: Envelope {
                record_id: record_id.into(),
                device_id: "rogue-device".into(),
                updated_at: 1,
                deleted: false,
                ciphertext: base64::engine::general_purpose::STANDARD.encode([7u8; 80]),
            },
        });
        seq
    }

    fn latest_seq(&self, vault: &str) -> i64 {
        let db = self.shared.1.lock().unwrap();
        db.vaults
            .get(vault)
            .and_then(|rows| rows.iter().map(|r| r.seq).max())
            .unwrap_or(0)
    }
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
    let server = start_server(MockAuth::with_global_token(TOKEN)).await;
    let url = server.url.clone();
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
    let server_bytes = server.received_bytes();
    let hay = String::from_utf8_lossy(&server_bytes).to_lowercase();
    for needle in [
        "rowan",
        "syncman",
        "bunnings",
        "08 2222 2222",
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
    let _dir = tempfile::tempdir().unwrap();
    let server = start_server(MockAuth::with_vault_token(
        "vault-one",
        "vault-one-token-123456",
    ))
    .await;
    let url = server.url.clone();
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

/// Brand-new phone: the only inputs are the scanned setup code and the master
/// password — no URL / vault id / token typing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_device_onboards_from_pairing_code() {
    use rcontact_core::pairing::PairingPayload;

    let dir = tempfile::tempdir().unwrap();
    let url = start_server(MockAuth::with_global_token(TOKEN)).await.url;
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

/// One-step invite onboarding: a brand-new, never-synced vault full of imported
/// contacts adopts a server-minted `vault_id` + token from an invite code and
/// pushes everything; a second device joining that id decrypts every contact.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invite_adoption_pushes_preimported_contacts_and_second_device_joins() {
    use rcontact_core::sync::{parse_sync_invite, INVITE_PREFIX};

    let dir = tempfile::tempdir().unwrap();
    // The server admin mints a vault id + a token that only works for that id.
    let minted_id = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    let minted_token = "minted-token-0123456789abcdef0123";
    let server = start_server(MockAuth::with_vault_token(minted_id, minted_token)).await;
    let code = format!(
        "{INVITE_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::json!({
                "v": 1, "url": format!("{}/", server.url), "vault_id": minted_id,
                "token": minted_token, "app": "rcontact", "label": "Brother"
            })
            .to_string()
        )
    );

    // ---------------- Device A: brand-new local vault, contacts imported, never synced
    let mut a = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "Brother",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let original_id = a.vault_id().to_string();
    assert_ne!(original_id, minted_id);
    let mut ids = Vec::new();
    for i in 0..25 {
        let mut c = Contact::new();
        c.first_name = format!("Imported{i}");
        c.last_name = "Person".into();
        c.phone = format!("08 5555 {i:04}");
        c.note1 = format!("secret note number {i}");
        if i % 5 == 0 {
            c.credentials.push(CredentialEntry::new(
                "Site",
                "https://x.example",
                "user",
                &format!("PwForContact{i}"),
            ));
        }
        ids.push(a.upsert_contact(c).unwrap().id);
    }
    // a trashed contact and a hard-deleted one (tombstone) must travel too
    a.trash_contact(&ids[1]).unwrap();
    a.delete_contact(&ids[2]).unwrap();
    // pretend a sync was never run, but vault looks "unsynced"
    assert!(a.sync_config().unwrap().is_none());
    assert_eq!(a.last_seq().unwrap(), 0);
    let before = snapshot(&a);

    // wrong password: nothing changes
    let invite = parse_sync_invite(&code).unwrap();
    assert_eq!(invite.label.as_deref(), Some("Brother"));
    let wrong = a.adopt_sync_invite(&invite, "not the password");
    assert!(matches!(wrong, Err(Error::WrongPassword)), "{wrong:?}");
    assert_eq!(a.vault_id(), original_id);
    assert!(a.sync_config().unwrap().is_none());

    a.adopt_sync_invite(&invite, PW).unwrap();
    assert_eq!(a.vault_id(), minted_id);
    assert_eq!(Vault::peek_vault_id(a.path()).unwrap(), minted_id);
    assert_eq!(snapshot(&a), before, "contacts unchanged in memory");
    let cfg = a.sync_config().unwrap().expect("sync configured");
    assert_eq!(cfg.server_url, server.url);
    assert_eq!(cfg.token, minted_token);
    // The adopted vault re-opens (everything re-sealed under the new id).
    let path_a = a.path().to_path_buf();
    drop(a);
    let mut a = Vault::open(&path_a, PW).unwrap();
    assert_eq!(a.vault_id(), minted_id);
    assert_eq!(snapshot(&a), before, "contacts decrypt after re-open");
    // Every record (25 contacts + meta + tombstone) is queued for the first push.
    let pending = a.pending_envelopes().unwrap();
    assert_eq!(pending.len(), a.raw_record_count().unwrap() as usize + 1);

    // A second adoption is refused once sync has been configured.
    let again = a.adopt_sync_invite(&invite, PW);
    assert!(matches!(again, Err(Error::Invalid(_))), "{again:?}");

    let client = SyncClient::from_config(&cfg).unwrap();
    let report = sync_vault(&mut a, &client).await.unwrap();
    assert!(report.pushed >= 27, "{report:?}");
    assert!(a.pending_envelopes().unwrap().is_empty());
    // A second sync is a no-op.
    assert_eq!(sync_vault(&mut a, &client).await.unwrap().pushed, 0);

    // The server never saw plaintext.
    let wire = String::from_utf8_lossy(&server.received_bytes()).into_owned();
    assert!(!wire.contains("Imported7") && !wire.contains("PwForContact10"));

    // ---------------- Device B joins the minted vault id with the same master password
    let b_cfg = invite.sync_config();
    let b_path = dir.path().join("b.vault");
    let wrong = join_vault(&b_path, &invite.vault_id, "nope", &b_cfg).await;
    assert!(matches!(wrong, Err(Error::WrongPassword)), "{wrong:?}");
    let (b, _r) = join_vault(&b_path, &invite.vault_id, PW, &b_cfg)
        .await
        .unwrap();
    assert_eq!(b.vault_id(), minted_id);
    assert_eq!(
        snapshot(&b),
        snapshot(&a),
        "device B decrypts every pre-imported contact"
    );
    assert_eq!(
        snapshot(&b).len(),
        23,
        "25 minus the trashed and the hard-deleted one"
    );
    assert_eq!(b.meta().name, "Brother");
    assert_eq!(
        find(&b, |c| c.first_name == "Imported10")[0].credentials[0].password,
        "PwForContact10"
    );
    // the trashed contact is still in Recently Deleted on B
    assert!(b.get_contact(&ids[1]).unwrap().deleted_at.is_some());
    assert!(b.get_contact(&ids[2]).is_none());

    // And a later edit on B reaches A.
    let mut b = b;
    let mut c = b.get_contact(&ids[0]).unwrap().clone();
    c.phone = "changed on B".into();
    b.upsert_contact(c).unwrap();
    let bclient = SyncClient::from_config(&b.sync_config().unwrap().unwrap()).unwrap();
    sync_vault(&mut b, &bclient).await.unwrap();
    sync_vault(&mut a, &client).await.unwrap();
    assert_eq!(a.get_contact(&ids[0]).unwrap().phone, "changed on B");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_envelope_holds_last_seq_until_it_is_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_server(MockAuth::with_global_token(TOKEN)).await;
    let cfg = SyncConfig {
        server_url: server.url.clone(),
        token: TOKEN.into(),
    };
    let client = SyncClient::from_config(&cfg).unwrap();
    let mut a = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "Home",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    a.set_sync_config(&cfg).unwrap();
    let mut first = Contact::new();
    first.first_name = "First".into();
    a.upsert_contact(first).unwrap();
    sync_vault(&mut a, &client).await.unwrap();
    let (mut b, rb) = join_vault(dir.path().join("b.vault"), a.vault_id(), PW, &cfg)
        .await
        .unwrap();
    assert_eq!(rb.rejected, 0);
    assert_eq!(b.last_sync_rejected().unwrap(), 0);

    // A bad envelope lands on the server, followed by a good one.
    let vid = a.vault_id().to_string();
    let bad_seq = server.inject_garbage(&vid, "bad-record-1");
    let mut later = Contact::new();
    later.first_name = "Later".into();
    let later = a.upsert_contact(later).unwrap();
    sync_vault(&mut a, &client).await.unwrap();
    assert!(server.latest_seq(&vid) > bad_seq);

    let r = sync_vault(&mut b, &client).await.unwrap();
    assert_eq!(r.rejected, 1, "{r:?}");
    assert!(
        b.get_contact(&later.id).is_some(),
        "valid records after the bad one are still applied"
    );
    assert_eq!(
        b.last_seq().unwrap(),
        bad_seq - 1,
        "last_seq must stop before the rejected envelope"
    );
    assert_eq!(r.latest_seq, bad_seq - 1);
    assert_eq!(b.last_sync_rejected().unwrap(), 1);

    // Not skipped on later syncs either: it is pulled and reported again.
    let r = sync_vault(&mut b, &client).await.unwrap();
    assert_eq!(r.rejected, 1, "{r:?}");
    assert_eq!(b.last_seq().unwrap(), bad_seq - 1);

    // B can still push while held back (push base = what it really merged).
    let mut from_b = Contact::new();
    from_b.first_name = "From B".into();
    let from_b = b.upsert_contact(from_b).unwrap();
    let r = sync_vault(&mut b, &client).await.unwrap();
    assert_eq!(r.pushed, 1, "{r:?}");
    assert_eq!(r.rejected, 1, "{r:?}");
    sync_vault(&mut a, &client).await.unwrap();
    assert!(a.get_contact(&from_b.id).is_some());

    // Once the server holds a valid version of that record, sync moves on.
    let mut fixed = Contact::new();
    fixed.id = "bad-record-1".into();
    fixed.first_name = "Fixed".into();
    a.upsert_contact(fixed).unwrap();
    sync_vault(&mut a, &client).await.unwrap();
    let r = sync_vault(&mut b, &client).await.unwrap();
    assert_eq!(r.rejected, 0, "{r:?}");
    assert_eq!(b.last_seq().unwrap(), server.latest_seq(&vid));
    assert_eq!(b.last_sync_rejected().unwrap(), 0);
    assert_eq!(b.get_contact("bad-record-1").unwrap().first_name, "Fixed");
    assert_eq!(snapshot(&a), snapshot(&b));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn join_fails_when_a_record_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let server = start_server(MockAuth::with_global_token(TOKEN)).await;
    let cfg = SyncConfig {
        server_url: server.url.clone(),
        token: TOKEN.into(),
    };
    let client = SyncClient::from_config(&cfg).unwrap();
    let mut a = Vault::create_with_kdf(
        dir.path().join("a.vault"),
        "Home",
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    a.set_sync_config(&cfg).unwrap();
    let mut c = Contact::new();
    c.first_name = "Someone".into();
    a.upsert_contact(c).unwrap();
    sync_vault(&mut a, &client).await.unwrap();
    server.inject_garbage(a.vault_id(), "bad-record-2");

    let b_path = dir.path().join("b.vault");
    let err = join_vault(&b_path, a.vault_id(), PW, &cfg)
        .await
        .expect_err("join must fail when a record is rejected");
    let msg = err.to_string();
    assert!(msg.contains("1 record(s)"), "{msg}");
    assert!(msg.contains("not added"), "{msg}");
    assert!(!b_path.exists(), "no half-made vault is left behind");
}
