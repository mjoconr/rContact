//! End-to-end shared-vault protocol against a local mock of rVaultSync
//! v0.4.0 + remote-wipe signals: creator provisioning, member invites,
//! role checks, member restrictions, and remote wipe on HTTP / SSE.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rcontact_core::crypto::KdfParams;
use rcontact_core::export::{export_contacts, ExportFormat};
use rcontact_core::links::{self, VaultFiles};
use rcontact_core::model::Contact;
use rcontact_core::sse::SyncEvent;
use rcontact_core::sync::{
    join_shared_vault, provision_shared_vault_with_kdf, sync_vault, CreateInviteRequest,
    EventsError, SyncClient,
};
use rcontact_core::vault::{SyncConfig, SyncRole, Vault};
use rcontact_core::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PW: &str = "shared master pw";
const CREATOR: &str = "creator-token-0123456789abcdef";
const KDF: fn() -> KdfParams = KdfParams::insecure_for_tests;

#[derive(Clone)]
struct TokenRec {
    id: String,
    vault_id: String,
    secret: String,
    role: String,
    label: String,
    revoked: bool,
}

#[derive(Clone)]
struct InviteRec {
    id: String,
    vault_id: String,
    code: String,
    label: String,
    redeemed: bool,
    revoked: bool,
}

#[derive(Default)]
struct MockState {
    next: u64,
    tokens: Vec<TokenRec>,
    invites: Vec<InviteRec>,
    envelopes: HashMap<String, Vec<rcontact_core::sync::StoredEnvelope>>,
    next_seq: i64,
    wiped: HashSet<String>,
    /// vault_id that belonged to a token, even after wipe/revoke.
    former: HashMap<String, String>,
}

impl MockState {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}-{}", self.next)
    }
    fn token_for(&self, vault: &str, secret: &str) -> Option<&TokenRec> {
        self.tokens
            .iter()
            .find(|t| t.vault_id == vault && t.secret == secret)
    }
}

type Shared = Arc<Mutex<MockState>>;

fn json(status: u16, body: serde_json::Value) -> (u16, String, &'static str) {
    (status, body.to_string(), "application/json")
}

fn err(status: u16, error: &str) -> (u16, String, &'static str) {
    json(
        status,
        serde_json::json!({"error": error, "latest_seq": null}),
    )
}

fn handle(
    state: &Shared,
    method: &str,
    target: &str,
    auth: Option<&str>,
    body: &[u8],
) -> (u16, String, &'static str) {
    let (path, _) = target.split_once('?').unwrap_or((target, ""));
    let bearer = auth.and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
    let mut st = state.lock().unwrap();

    if method == "POST" && path == "/v1/vaults" {
        if bearer != CREATOR {
            return err(401, "unauthorized");
        }
        let req: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::json!({}));
        let vault_id = req
            .get("vault_id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| st.id("vault"));
        let token = format!("owner-secret-{}", st.next + 1);
        let token_id = st.id("tok");
        st.tokens.push(TokenRec {
            id: token_id.clone(),
            vault_id: vault_id.clone(),
            secret: token.clone(),
            role: "owner".into(),
            label: req
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .into(),
            revoked: false,
        });
        st.former.insert(token.clone(), vault_id.clone());
        return json(
            201,
            serde_json::json!({
                "vault_id": vault_id,
                "token": token,
                "token_id": token_id,
                "role": "owner",
                "label": ""
            }),
        );
    }

    if method == "POST" && path == "/v1/invites/redeem" {
        let req: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::json!({}));
        let code = req.get("code").and_then(|v| v.as_str()).unwrap_or("");
        let Some(inv) = st
            .invites
            .iter_mut()
            .find(|i| i.code == code && !i.redeemed && !i.revoked)
        else {
            return err(403, "invalid invite");
        };
        inv.redeemed = true;
        let vault_id = inv.vault_id.clone();
        let token = format!("member-secret-{}", st.next + 1);
        let token_id = st.id("tok");
        st.tokens.push(TokenRec {
            id: token_id.clone(),
            vault_id: vault_id.clone(),
            secret: token.clone(),
            role: "member".into(),
            label: "member".into(),
            revoked: false,
        });
        st.former.insert(token.clone(), vault_id.clone());
        return json(
            200,
            serde_json::json!({
                "vault_id": vault_id,
                "token": token,
                "token_id": token_id,
                "role": "member",
                "label": ""
            }),
        );
    }

    let Some(rest) = path.strip_prefix("/v1/vaults/") else {
        return err(404, "not found");
    };

    // DELETE /v1/vaults/{id}
    if method == "DELETE" && !rest.contains('/') {
        let vault = rest.to_string();
        let Some(tok) = st.token_for(&vault, bearer).cloned() else {
            return access_denied(&st, &vault, bearer);
        };
        if tok.revoked {
            return revoked();
        }
        if tok.role != "owner" {
            return err(403, "forbidden");
        }
        st.envelopes.remove(&vault);
        for t in &mut st.tokens {
            if t.vault_id == vault {
                t.revoked = true;
            }
        }
        st.wiped.insert(vault.clone());
        return json(
            200,
            serde_json::json!({"vault_id": vault, "status": "wiped", "wiped_at": 1_700_000_000_000i64}),
        );
    }

    let Some((vault, action)) = rest.split_once('/') else {
        return err(404, "not found");
    };
    let vault = vault.to_string();

    if st.wiped.contains(&vault) {
        return access_denied(&st, &vault, bearer);
    }

    // Owner membership routes
    if action == "invites" && method == "POST" {
        let Some(tok) = st.token_for(&vault, bearer).cloned() else {
            return access_denied(&st, &vault, bearer);
        };
        if tok.revoked {
            return revoked();
        }
        if tok.role != "owner" {
            return err(403, "forbidden");
        }
        let req: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::json!({}));
        let label = req
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let id = st.id("inv");
        let code = format!("rvault-join:v1:{:064x}", st.next);
        st.invites.push(InviteRec {
            id: id.clone(),
            vault_id: vault.clone(),
            code: code.clone(),
            label: label.clone(),
            redeemed: false,
            revoked: false,
        });
        return json(
            201,
            serde_json::json!({
                "invite_id": id,
                "vault_id": vault,
                "code": code,
                "expires_at": 1_800_000_000_000i64,
                "label": label
            }),
        );
    }
    if action == "invites" && method == "GET" {
        let Some(tok) = st.token_for(&vault, bearer).cloned() else {
            return access_denied(&st, &vault, bearer);
        };
        if tok.role != "owner" {
            return err(403, "forbidden");
        }
        let invites: Vec<_> = st
            .invites
            .iter()
            .filter(|i| i.vault_id == vault)
            .map(|i| {
                serde_json::json!({
                    "id": i.id,
                    "label": i.label,
                    "created_at": 1,
                    "expires_at": 2,
                    "redeemed_at": if i.redeemed { Some(3) } else { None },
                    "revoked_at": if i.revoked { Some(4) } else { None },
                })
            })
            .collect();
        return json(200, serde_json::json!({"invites": invites}));
    }
    if let Some(invite_id) = action.strip_prefix("invites/") {
        if let Some(invite_id) = invite_id.strip_suffix("/revoke") {
            if method == "POST" {
                if let Some(inv) = st.invites.iter_mut().find(|i| i.id == invite_id) {
                    inv.revoked = true;
                }
                return json(200, serde_json::json!({"ok": true}));
            }
        }
    }
    if action == "tokens" && method == "GET" {
        let Some(tok) = st.token_for(&vault, bearer).cloned() else {
            return access_denied(&st, &vault, bearer);
        };
        if tok.role != "owner" {
            return err(403, "forbidden");
        }
        let tokens: Vec<_> = st
            .tokens
            .iter()
            .filter(|t| t.vault_id == vault)
            .map(|t| {
                serde_json::json!({
                    "id": t.id,
                    "label": t.label,
                    "role": t.role,
                    "created_at": 1,
                    "last_used_at": 2,
                    "revoked_at": if t.revoked { Some(3) } else { None },
                })
            })
            .collect();
        return json(200, serde_json::json!({"tokens": tokens}));
    }
    if action == "tokens" && method == "POST" {
        let token = format!("member-secret-{}", st.next + 1);
        let token_id = st.id("tok");
        st.tokens.push(TokenRec {
            id: token_id.clone(),
            vault_id: vault.clone(),
            secret: token.clone(),
            role: "member".into(),
            label: "".into(),
            revoked: false,
        });
        st.former.insert(token.clone(), vault.clone());
        return json(
            201,
            serde_json::json!({
                "vault_id": vault,
                "token": token,
                "token_id": token_id,
                "role": "member",
                "label": ""
            }),
        );
    }
    if let Some(token_id) = action.strip_prefix("tokens/") {
        if let Some(token_id) = token_id.strip_suffix("/revoke") {
            if method == "POST" {
                if let Some(t) = st.tokens.iter_mut().find(|t| t.id == token_id) {
                    t.revoked = true;
                }
                return json(200, serde_json::json!({"ok": true}));
            }
        }
    }

    // Sync + status: need a live token
    let Some(tok) = st.token_for(&vault, bearer).cloned() else {
        return access_denied(&st, &vault, bearer);
    };
    if tok.revoked {
        return revoked();
    }

    match (method, action) {
        ("GET", "status") => json(
            200,
            serde_json::json!({
                "vault_id": vault,
                "status": "active",
                "role": tok.role,
                "token_id": tok.id,
                "label": tok.label
            }),
        ),
        ("GET", "pull") => {
            let rows = st.envelopes.get(&vault).cloned().unwrap_or_default();
            let latest = rows.iter().map(|r| r.seq).max().unwrap_or(0);
            json(
                200,
                serde_json::json!({"envelopes": rows, "latest_seq": latest, "has_more": false}),
            )
        }
        ("POST", "push") => {
            let req: rcontact_core::sync::PushRequest = serde_json::from_slice(body).unwrap();
            for e in req.envelopes {
                st.next_seq += 1;
                let seq = st.next_seq;
                let rows = st.envelopes.entry(vault.clone()).or_default();
                rows.retain(|r| r.envelope.record_id != e.record_id);
                rows.push(rcontact_core::sync::StoredEnvelope { seq, envelope: e });
            }
            let latest = st.next_seq;
            json(
                200,
                serde_json::json!({"accepted": 1, "latest_seq": latest}),
            )
        }
        ("GET", "events") => (200, String::new(), "sse-hold"),
        _ => err(404, "not found"),
    }
}

fn revoked() -> (u16, String, &'static str) {
    json(
        403,
        serde_json::json!({
            "error": "token_revoked",
            "latest_seq": null,
            "message": "this vault sync token has been revoked"
        }),
    )
}

fn wiped(vault: &str) -> (u16, String, &'static str) {
    json(
        410,
        serde_json::json!({
            "error": "vault_wiped",
            "latest_seq": null,
            "vault_id": vault,
            "wiped_at": 1_700_000_000_000i64
        }),
    )
}

fn access_denied(st: &MockState, vault: &str, bearer: &str) -> (u16, String, &'static str) {
    if st.wiped.contains(vault) && st.former.get(bearer).map(String::as_str) == Some(vault) {
        return wiped(vault);
    }
    if st
        .tokens
        .iter()
        .any(|t| t.secret == bearer && t.vault_id == vault && t.revoked)
    {
        return revoked();
    }
    err(401, "unauthorized")
}

async fn serve_conn(mut sock: tokio::net::TcpStream, state: Shared, sse_event: Arc<Mutex<Option<String>>>) {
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
    let (status, out, kind) = handle(&state, &method, &target, auth.as_deref(), &body);
    if kind == "sse-hold" {
        let _ = sock
            .write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\n\r\nevent: ready\ndata: {\"seq\":0}\n\n",
            )
            .await;
        // Wait until the test publishes an access-loss event, then close.
        for _ in 0..50 {
            let pending = sse_event.lock().unwrap().clone();
            if let Some(ev) = pending {
                let _ = sock.write_all(ev.as_bytes()).await;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = sock.shutdown().await;
        return;
    }
    if kind == "sse" {
        let resp = format!(
            "HTTP/1.1 {status} X\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
            out.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        return;
    }
    let resp = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
        out.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

struct Mock {
    url: String,
    state: Shared,
    sse_event: Arc<Mutex<Option<String>>>,
}

async fn start() -> Mock {
    let state: Shared = Arc::new(Mutex::new(MockState::default()));
    let sse_event = Arc::new(Mutex::new(None));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s = Arc::clone(&state);
    let e = Arc::clone(&sse_event);
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(serve_conn(sock, Arc::clone(&s), Arc::clone(&e)));
        }
    });
    Mock {
        url: format!("http://{addr}"),
        state,
        sse_event,
    }
}

fn vault_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.vault"))
}

/// Apply the client's remote-wipe rule: only explicit access-loss deletes.
fn maybe_wipe_local(path: &Path, err: &Error) -> bool {
    if err.is_access_lost() {
        let _ = Vault::delete_closed_vault_file(path);
        true
    } else {
        false
    }
}

#[tokio::test]
async fn creator_token_provisions_owner_vault() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = vault_path(dir.path(), "shared");
    let (vault, created, _) = provision_shared_vault_with_kdf(
        &path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        Some("Owner phone"),
        KDF(),
    )
    .await
    .unwrap();
    assert_eq!(created.role, "owner");
    assert_eq!(vault.sync_role().unwrap(), SyncRole::Owner);
    assert!(vault.sync_config().unwrap().is_some());
    assert!(path.exists());
}

#[tokio::test]
async fn member_invite_redemption_stores_member_role() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let owner_path = vault_path(dir.path(), "owner");
    let (owner, _, _) = provision_shared_vault_with_kdf(
        &owner_path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        None,
        KDF(),
    )
    .await
    .unwrap();
    let cfg = owner.sync_config().unwrap().unwrap();
    let client = SyncClient::from_config(&cfg).unwrap();
    let invite = client
        .create_invite(
            owner.vault_id(),
            &CreateInviteRequest {
                label: Some("Pat".into()),
                expires_in_secs: None,
            },
        )
        .await
        .unwrap();
    assert!(invite.code.starts_with("rvault-join:v1:"));

    // Member vault lives in the "private" folder of this test (the temp dir).
    let member_path = vault_path(dir.path(), "member");
    let (member, redeemed, _) =
        join_shared_vault(&member_path, &mock.url, &invite.code, PW, Some("Pat phone"))
            .await
            .unwrap();
    assert_eq!(redeemed.role, "member");
    assert_eq!(member.sync_role().unwrap(), SyncRole::Member);
    assert!(member_path.exists());
    assert!(member_path.starts_with(dir.path()));
}

#[tokio::test]
async fn member_restrictions_export_backup_move_out() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let owner_path = vault_path(dir.path(), "owner");
    let (mut owner, _, _) = provision_shared_vault_with_kdf(
        &owner_path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        None,
        KDF(),
    )
    .await
    .unwrap();
    let mut c = Contact::new();
    c.company = "Shared Co".into();
    owner.upsert_contact(c).unwrap();
    let cfg = owner.sync_config().unwrap().unwrap();
    sync_vault(&mut owner, &SyncClient::from_config(&cfg).unwrap())
        .await
        .unwrap();

    let invite = SyncClient::from_config(&cfg)
        .unwrap()
        .create_invite(owner.vault_id(), &CreateInviteRequest::default())
        .await
        .unwrap();
    let member_path = vault_path(dir.path(), "member");
    let (mut member, _, _) =
        join_shared_vault(&member_path, &mock.url, &invite.code, PW, None)
            .await
            .unwrap();
    assert_eq!(member.sync_role().unwrap(), SyncRole::Member);

    // Editing inside the member vault works.
    let mut edit = member.contacts().next().cloned().expect("pulled contact");
    edit.company = "Shared Co Edited".into();
    member.upsert_contact(edit).unwrap();
    assert_eq!(
        member.contacts().next().unwrap().company,
        "Shared Co Edited"
    );

    let err = export_contacts(&member, &HashMap::new(), ExportFormat::Json)
        .unwrap_err()
        .to_string();
    assert!(err.contains("member vault"), "{err}");
    assert!(member
        .backup_to(dir.path().join("member-backup.vault"))
        .is_err());

    let personal_path = vault_path(dir.path(), "personal");
    let mut personal =
        Vault::create_with_kdf(&personal_path, "Personal", PW, KDF()).unwrap();
    let mut home = Contact::new();
    home.company = "Home Co".into();
    personal.upsert_contact(home).unwrap();

    let member_id = member.contacts().next().unwrap().id.clone();
    let move_err = member
        .transfer_contact_to(&member_id, &mut personal, false, false, false)
        .unwrap_err()
        .to_string();
    assert!(move_err.contains("cannot be moved"), "{move_err}");

    // Moving *into* the member vault is allowed.
    let home_id = personal.contacts().next().unwrap().id.clone();
    personal
        .transfer_contact_to(&home_id, &mut member, false, false, false)
        .unwrap();

    // Personal export skips contacts that live in the linked member vault.
    let mut files = VaultFiles::new();
    files.insert(member.vault_id().to_string(), member_path.clone());
    links::link_vault(&mut personal, &member_path, PW, &files).unwrap();
    let mut linked = HashMap::new();
    linked.insert(member.vault_id().to_string(), member);
    let json = export_contacts(&personal, &linked, ExportFormat::Json).unwrap();
    assert!(!json.contains("Shared Co Edited"), "{json}");
}

#[tokio::test]
async fn http_403_token_revoked_wipes_local_file_401_and_network_do_not() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let path = vault_path(dir.path(), "member");
    let owner_path = vault_path(dir.path(), "owner");
    let (owner, _, _) = provision_shared_vault_with_kdf(
        &owner_path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        None,
        KDF(),
    )
    .await
    .unwrap();
    let cfg = owner.sync_config().unwrap().unwrap();
    let invite = SyncClient::from_config(&cfg)
        .unwrap()
        .create_invite(owner.vault_id(), &CreateInviteRequest::default())
        .await
        .unwrap();
    let (mut member, redeemed, _) =
        join_shared_vault(&path, &mock.url, &invite.code, PW, None)
            .await
            .unwrap();

    // Generic 401 (wrong token) must not delete the file.
    member
        .set_sync_config(&SyncConfig {
            server_url: mock.url.clone(),
            token: "definitely-not-the-token".into(),
        })
        .unwrap();
    let bad = SyncClient::from_config(&member.sync_config().unwrap().unwrap()).unwrap();
    let e = sync_vault(&mut member, &bad).await.unwrap_err();
    assert!(!e.is_access_lost(), "{e}");
    assert!(!maybe_wipe_local(&path, &e));
    assert!(path.exists());

    // Restore the real token, then revoke it.
    member
        .set_sync_config(&SyncConfig {
            server_url: mock.url.clone(),
            token: redeemed.token.clone(),
        })
        .unwrap();
    {
        let mut st = mock.state.lock().unwrap();
        if let Some(t) = st.tokens.iter_mut().find(|t| t.secret == redeemed.token) {
            t.revoked = true;
        }
    }
    let client = SyncClient::from_config(&member.sync_config().unwrap().unwrap()).unwrap();
    let e = sync_vault(&mut member, &client).await.unwrap_err();
    assert!(matches!(e, Error::TokenRevoked), "{e}");
    drop(member);
    assert!(maybe_wipe_local(&path, &e));
    assert!(!path.exists());

    // Network failure: nothing listening.
    let gone = vault_path(dir.path(), "offline");
    let mut offline = Vault::create_with_kdf(&gone, "Offline", PW, KDF()).unwrap();
    offline
        .set_sync_config(&SyncConfig {
            server_url: "http://127.0.0.1:1".into(),
            token: "tok".into(),
        })
        .unwrap();
    let client = SyncClient::from_config(&offline.sync_config().unwrap().unwrap()).unwrap();
    let e = sync_vault(&mut offline, &client).await.unwrap_err();
    assert!(!e.is_access_lost(), "{e}");
    drop(offline);
    assert!(!maybe_wipe_local(&gone, &e));
    assert!(gone.exists());
}

#[tokio::test]
async fn http_410_vault_wiped_deletes_local_and_unlinks() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let owner_path = vault_path(dir.path(), "owner");
    let (owner, _, _) = provision_shared_vault_with_kdf(
        &owner_path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        None,
        KDF(),
    )
    .await
    .unwrap();
    let owner_cfg = owner.sync_config().unwrap().unwrap();
    let invite = SyncClient::from_config(&owner_cfg)
        .unwrap()
        .create_invite(owner.vault_id(), &CreateInviteRequest::default())
        .await
        .unwrap();
    let member_path = vault_path(dir.path(), "member");
    let (member, _, _) =
        join_shared_vault(&member_path, &mock.url, &invite.code, PW, None)
            .await
            .unwrap();
    let member_id = member.vault_id().to_string();
    drop(member);

    let personal_path = vault_path(dir.path(), "personal");
    let mut personal =
        Vault::create_with_kdf(&personal_path, "Personal", PW, KDF()).unwrap();
    let mut files = VaultFiles::new();
    files.insert(member_id.clone(), member_path.clone());
    links::link_vault(&mut personal, &member_path, PW, &files).unwrap();
    assert_eq!(personal.links().len(), 1);

    SyncClient::from_config(&owner_cfg)
        .unwrap()
        .wipe_vault(owner.vault_id())
        .await
        .unwrap();

    let mut member = Vault::open(&member_path, PW).unwrap();
    let client = SyncClient::from_config(&member.sync_config().unwrap().unwrap()).unwrap();
    let e = sync_vault(&mut member, &client).await.unwrap_err();
    assert!(matches!(e, Error::VaultWiped { .. }), "{e}");
    drop(member);
    personal.remove_link(&member_id).unwrap();
    assert!(personal.links().is_empty());
    assert!(maybe_wipe_local(&member_path, &e));
    assert!(!member_path.exists());
}

#[tokio::test]
async fn sse_token_revoked_and_vault_wiped_are_access_lost() {
    let mock = start().await;
    let dir = tempfile::tempdir().unwrap();
    let owner_path = vault_path(dir.path(), "owner");
    let (owner, created, _) = provision_shared_vault_with_kdf(
        &owner_path,
        "Company",
        PW,
        &mock.url,
        CREATOR,
        None,
        KDF(),
    )
    .await
    .unwrap();

    *mock.sse_event.lock().unwrap() = Some(
        "event: token_revoked\ndata: {\"vault_id\":\"x\",\"reason\":\"token_revoked\"}\n\n".into(),
    );
    let client = SyncClient::new(&mock.url, &created.token).unwrap();
    let mut stream = client
        .open_events(owner.vault_id(), Duration::from_secs(5))
        .await
        .unwrap();
    let _ready = stream.next_event().await.unwrap();
    let ev = stream.next_event().await.unwrap().unwrap();
    assert!(matches!(ev, SyncEvent::TokenRevoked { .. }), "{ev:?}");
    assert!(ev.is_access_lost());

    *mock.sse_event.lock().unwrap() = Some(
        "event: vault_wiped\ndata: {\"vault_id\":\"x\",\"reason\":\"vault_wiped\"}\n\n".into(),
    );
    let mut stream = client
        .open_events(owner.vault_id(), Duration::from_secs(5))
        .await
        .unwrap();
    let _ready = stream.next_event().await.unwrap();
    let ev = stream.next_event().await.unwrap().unwrap();
    assert!(matches!(ev, SyncEvent::VaultWiped { .. }), "{ev:?}");
}

#[tokio::test]
async fn sse_open_403_token_revoked_is_not_generic_unauthorized() {
    // Dedicated one-shot server: 403 + token_revoked body.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = sock.read(&mut buf).await;
        let body = r#"{"error":"token_revoked","latest_seq":null,"message":"this vault sync token has been revoked"}"#;
        let resp = format!(
            "HTTP/1.1 403 Forbidden\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    let client = SyncClient::new(&url, "tok").unwrap();
    let r = client
        .open_events("vault-a", Duration::from_secs(2))
        .await;
    assert!(matches!(r, Err(EventsError::TokenRevoked)));
}
