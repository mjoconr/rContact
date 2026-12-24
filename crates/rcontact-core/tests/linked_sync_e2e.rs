//! Two users sharing one linked Company Vault through a local mock of the
//! rVaultSync protocol. Link metadata stays inside each user's personal vault;
//! shared contacts stay a single source of truth in the Company Vault.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use rcontact_core::crypto::KdfParams;
use rcontact_core::links::{combined_search, link_vault, unlock_linked};
use rcontact_core::model::Contact;
use rcontact_core::sync::{join_vault, sync_vault, PushRequest, StoredEnvelope, SyncClient};
use rcontact_core::vault::{SyncConfig, Vault};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOKEN: &str = "test-token-0123456789abcdef";
const PAGE_LEN: usize = 500;
const PERSONAL_A: &str = "alice personal pw";
const PERSONAL_B: &str = "bob personal pw";
const COMPANY_PW: &str = "company shared pw";

#[derive(Default)]
struct MockDb {
    next_seq: i64,
    vaults: HashMap<String, Vec<StoredEnvelope>>,
}

type Shared = Arc<Mutex<MockDb>>;

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn handle(
    db: &Shared,
    method: &str,
    target: &str,
    auth: Option<&str>,
    body: &[u8],
) -> (u16, String) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method == "GET" && path == "/health" {
        return (200, serde_json::json!({"status": "ok"}).to_string());
    }
    let Some(rest) = path.strip_prefix("/v1/vaults/") else {
        return (404, "{}".into());
    };
    let Some((vault, action)) = rest.rsplit_once('/') else {
        return (404, "{}".into());
    };
    if !valid_id(vault) {
        return (400, "{}".into());
    }
    let token = auth.and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
    if token != TOKEN {
        return (401, "{}".into());
    }
    // Key bundle fetch used by join_vault.
    if method == "GET" && action == "keybundle" {
        let db = db.lock().unwrap();
        let Some(rows) = db.vaults.get(vault) else {
            return (404, "{}".into());
        };
        let Some(row) = rows.iter().find(|r| r.envelope.record_id == "__keyring__") else {
            return (404, "{}".into());
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&row.envelope.ciphertext)
            .unwrap();
        return (200, String::from_utf8(bytes).unwrap());
    }
    let mut db = db.lock().unwrap();
    let latest = |db: &MockDb| {
        db.vaults
            .get(vault)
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
                .get(vault)
                .map(|rows| rows.iter().filter(|r| r.seq > since).cloned().collect())
                .unwrap_or_default();
            rows.sort_by_key(|r| r.seq);
            let has_more = rows.len() > PAGE_LEN;
            rows.truncate(PAGE_LEN);
            let latest_seq = latest(&db);
            (
                200,
                serde_json::json!({"envelopes": rows, "latest_seq": latest_seq, "has_more": has_more})
                    .to_string(),
            )
        }
        ("POST", "push") => {
            let Ok(req) = serde_json::from_slice::<PushRequest>(body) else {
                return (400, "{}".into());
            };
            let conflict = db.vaults.get(vault).is_some_and(|rows| {
                req.envelopes.iter().any(|e| {
                    rows.iter()
                        .any(|r| r.envelope.record_id == e.record_id && r.seq > req.base_seq)
                })
            });
            if conflict {
                let l = latest(&db);
                return (
                    409,
                    serde_json::json!({"error": "conflict", "latest_seq": l}).to_string(),
                );
            }
            for e in req.envelopes.iter() {
                db.next_seq += 1;
                let seq = db.next_seq;
                let rows = db.vaults.entry(vault.to_string()).or_default();
                rows.retain(|r| r.envelope.record_id != e.record_id);
                rows.push(StoredEnvelope {
                    seq,
                    envelope: e.clone(),
                });
            }
            let l = latest(&db);
            (
                200,
                serde_json::json!({"accepted": req.envelopes.len(), "latest_seq": l}).to_string(),
            )
        }
        _ => (404, "{}".into()),
    }
}

async fn serve_conn(mut sock: tokio::net::TcpStream, shared: Shared) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 16384];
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
    let (status, out) = handle(&shared, &method, &target, auth.as_deref(), &body);
    let resp = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
        out.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
}

async fn start_server() -> String {
    let shared: Shared = Arc::new(Mutex::new(MockDb::default()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(serve_conn(sock, Arc::clone(&shared)));
        }
    });
    format!("http://{addr}")
}

fn contact(company: &str, last: &str, first: &str) -> Contact {
    let mut c = Contact::new();
    c.company = company.into();
    c.last_name = last.into();
    c.first_name = first.into();
    c
}

async fn sync(v: &mut Vault, url: &str) {
    let cfg = SyncConfig {
        server_url: url.into(),
        token: TOKEN.into(),
    };
    let client = SyncClient::from_config(&cfg).unwrap();
    sync_vault(v, &client).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_users_see_shared_contacts_inline_without_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let url = start_server().await;
    let cfg = SyncConfig {
        server_url: url.clone(),
        token: TOKEN.into(),
    };

    // Shared Company Vault, created on A's device and synced.
    let co_a_path = dir.path().join("company-a.vault");
    let mut company_a = Vault::create_with_kdf(
        &co_a_path,
        "Company Vault",
        COMPANY_PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    company_a.set_sync_config(&cfg).unwrap();
    let alice = company_a
        .upsert_contact(contact("Acme", "Nguyen", "Alice"))
        .unwrap();
    sync(&mut company_a, &url).await;
    let co_id = company_a.vault_id().to_string();

    // Client A: Personal vault linked to the Company Vault.
    let personal_a_path = dir.path().join("personal-a.vault");
    let mut personal_a = Vault::create_with_kdf(
        &personal_a_path,
        "Personal",
        PERSONAL_A,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let bob = personal_a
        .upsert_contact(contact("Home Co", "Baker", "Bob"))
        .unwrap();
    let mut files_a = HashMap::new();
    files_a.insert(co_id.clone(), co_a_path.clone());
    let company_a = link_vault(&mut personal_a, &co_a_path, COMPANY_PW, &files_a).unwrap();
    let mut linked_a = HashMap::new();
    linked_a.insert(co_id.clone(), company_a);

    // Client B joins the same Company Vault and links it from their Personal vault.
    let co_b_path = dir.path().join("company-b.vault");
    let (mut company_b, _) = join_vault(&co_b_path, &co_id, COMPANY_PW, &cfg)
        .await
        .unwrap();
    let personal_b_path = dir.path().join("personal-b.vault");
    let mut personal_b = Vault::create_with_kdf(
        &personal_b_path,
        "Personal",
        PERSONAL_B,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    let mut files_b = HashMap::new();
    files_b.insert(co_id.clone(), co_b_path.clone());
    drop(company_b);
    company_b = link_vault(&mut personal_b, &co_b_path, COMPANY_PW, &files_b).unwrap();

    // A moves Bob into the shared vault and adds Priya, then syncs the company vault.
    {
        let co = linked_a.get_mut(&co_id).unwrap();
        personal_a
            .move_contact_to(&bob.id, co, false, false)
            .unwrap();
        co.upsert_contact(contact("Acme", "Patel", "Priya"))
            .unwrap();
        sync(co, &url).await;
    }

    // B unlocks Personal, auto-unlocks the linked Company Vault, syncs, sees both inline.
    drop(personal_b);
    drop(company_b);
    let personal_b = Vault::open(&personal_b_path, PERSONAL_B).unwrap();
    let (mut linked_b, notices) = unlock_linked(&personal_b, &files_b);
    assert!(notices.is_empty(), "{notices:?}");
    sync(linked_b.get_mut(&co_id).unwrap(), &url).await;
    let list_b = combined_search(&personal_b, &linked_b, "", None);
    let names: Vec<_> = list_b.iter().map(|c| c.last_name.as_str()).collect();
    assert!(names.contains(&"Baker"), "{names:?}");
    assert!(names.contains(&"Patel"), "{names:?}");
    assert!(names.contains(&"Nguyen"), "{names:?}");
    assert!(list_b
        .iter()
        .all(|c| c.linked && c.vault_name == "Company Vault"));
    assert_eq!(personal_b.contact_count(), 0);
    assert_eq!(
        list_b.iter().filter(|c| c.last_name == "Baker").count(),
        1,
        "moved contact must not be duplicated"
    );

    // B edits Alice in the shared vault and syncs.
    {
        let co = linked_b.get_mut(&co_id).unwrap();
        let mut c = co.get_contact(&alice.id).unwrap().clone();
        c.phone = "555-0199".into();
        co.upsert_contact(c).unwrap();
        sync(co, &url).await;
    }

    // A syncs and sees the update, still without duplicates.
    sync(linked_a.get_mut(&co_id).unwrap(), &url).await;
    let alice_a = linked_a
        .get(&co_id)
        .unwrap()
        .get_contact(&alice.id)
        .unwrap();
    assert_eq!(alice_a.phone, "555-0199");
    assert!(personal_a.get_contact(&alice.id).is_none());
    let list_a = combined_search(&personal_a, &linked_a, "", None);
    assert_eq!(list_a.iter().filter(|c| c.last_name == "Nguyen").count(), 1);
    assert_eq!(list_a.len(), 3);
}
