//! Offline-first sync with the self-hosted sync server
//! ([rVaultSync](https://github.com/mjoconr/rVaultSync), `rvault-sync-server`).
//!
//! The server only ever sees [`Envelope`]s: record UUID, timestamp, device id,
//! deleted flag and an opaque XChaCha20-Poly1305 ciphertext. The master
//! password and data key never leave the device.
//!
//! Protocol (all JSON over HTTPS, `Authorization: Bearer <token>`):
//! * `GET  /health`
//! * `GET  /v1/vaults/{vault_id}/pull?since={seq}` → [`PullResponse`]
//! * `POST /v1/vaults/{vault_id}/push` with [`PushRequest`] → [`PushResponse`],
//!   or **409** if any pushed record changed on the server after `base_seq`
//!   (optimistic concurrency — the client then pulls, merges and retries).
//! * `GET  /v1/vaults/{vault_id}/events` (SSE, rVaultSync v0.2.0+): `ready` /
//!   `update` events carrying only sequence numbers, see [`crate::sse`].
//!   rVaultSync v0.4.0+ also sends `token_revoked` / `vault_wiped`.
//! * `GET  /v1/vaults/{vault_id}/status` — role and wipe/revoke check-in.
//! * `POST /v1/vaults` — creator-token vault provisioning.
//! * Owner membership: invites, tokens, revoke, `DELETE` wipe.
//! * `POST /v1/invites/redeem` — join a shared vault with `rvault-join:v1:…`.

use std::collections::VecDeque;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::crypto::{self, KeyBundle};
use crate::model::KEYRING_RECORD_ID;
use crate::sse::{SseParser, SyncEvent};
use crate::vault::{ApplyReport, SyncConfig, SyncRole, Vault};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub record_id: String,
    pub device_id: String,
    pub updated_at: i64,
    pub deleted: bool,
    /// Base64 ciphertext (empty for tombstones).
    pub ciphertext: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEnvelope {
    pub seq: i64,
    #[serde(flatten)]
    pub envelope: Envelope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushRequest {
    /// Highest server seq this client has pulled and merged.
    pub base_seq: i64,
    pub envelopes: Vec<Envelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushResponse {
    pub accepted: usize,
    pub latest_seq: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullResponse {
    pub envelopes: Vec<StoredEnvelope>,
    pub latest_seq: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: String,
    #[serde(default)]
    pub latest_seq: Option<i64>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub vault_id: Option<String>,
    #[serde(default)]
    pub wiped_at: Option<i64>,
}

/// `GET /v1/vaults/{vault_id}/status`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStatusResponse {
    pub vault_id: String,
    pub status: String,
    pub role: String,
    pub token_id: String,
    #[serde(default)]
    pub label: String,
}

/// `POST /v1/vaults` with a creator token.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateVaultRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreateVaultResponse {
    pub vault_id: String,
    pub token: String,
    pub token_id: String,
    pub role: String,
    #[serde(default)]
    pub label: String,
}

impl std::fmt::Debug for CreateVaultResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateVaultResponse")
            .field("vault_id", &self.vault_id)
            .field("token", &"<redacted>")
            .field("token_id", &self.token_id)
            .field("role", &self.role)
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateInviteRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in_secs: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CreateInviteResponse {
    pub invite_id: String,
    pub vault_id: String,
    pub code: String,
    pub expires_at: i64,
    #[serde(default)]
    pub label: String,
}

impl std::fmt::Debug for CreateInviteResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateInviteResponse")
            .field("invite_id", &self.invite_id)
            .field("vault_id", &self.vault_id)
            .field("code", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RedeemInviteRequest {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl std::fmt::Debug for RedeemInviteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedeemInviteRequest")
            .field("code", &"<redacted>")
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RedeemInviteResponse {
    pub vault_id: String,
    pub token: String,
    pub token_id: String,
    pub role: String,
    #[serde(default)]
    pub label: String,
}

impl std::fmt::Debug for RedeemInviteResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedeemInviteResponse")
            .field("vault_id", &self.vault_id)
            .field("token", &"<redacted>")
            .field("token_id", &self.token_id)
            .field("role", &self.role)
            .field("label", &self.label)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenMeta {
    pub id: String,
    pub label: String,
    pub role: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListTokensResponse {
    pub tokens: Vec<TokenMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InviteMeta {
    pub id: String,
    pub label: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub redeemed_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListInvitesResponse {
    pub invites: Vec<InviteMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WipeVaultResponse {
    pub vault_id: String,
    pub status: String,
    pub wiped_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MintMemberRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MintMemberResponse {
    pub vault_id: String,
    pub token: String,
    pub token_id: String,
    pub role: String,
    #[serde(default)]
    pub label: String,
}

impl std::fmt::Debug for MintMemberResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MintMemberResponse")
            .field("vault_id", &self.vault_id)
            .field("token", &"<redacted>")
            .field("token_id", &self.token_id)
            .field("role", &self.role)
            .field("label", &self.label)
            .finish()
    }
}

/// Result of one [`sync_vault`] run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub pulled: usize,
    pub pushed: usize,
    /// Records whose local copy actually changed because of this sync (as
    /// opposed to `pulled`, which also counts our own pushes echoed back).
    #[serde(default)]
    pub applied: usize,
    pub merged: usize,
    pub conflicts: usize,
    pub conflict_copies: usize,
    pub rejected: usize,
    pub retries: usize,
    pub latest_seq: i64,
}

/// Why the live-sync event stream could not be opened.
#[derive(Debug)]
pub enum EventsError {
    /// 404 / 405: an older server without `/events` (e.g. rVaultSync v0.1.0).
    Unsupported,
    /// 401: the token was rejected (mistyped, unknown, or for another vault).
    Unauthorized,
    /// 403 `token_revoked`: this token was revoked. Wipe the local shared vault.
    TokenRevoked,
    /// 410 `vault_wiped`: the owner wiped the vault. Wipe the local copy.
    VaultWiped,
    /// Network or other server problem; worth retrying with backoff.
    Other(Error),
}

impl EventsError {
    pub fn is_access_lost(&self) -> bool {
        matches!(self, EventsError::TokenRevoked | EventsError::VaultWiped)
    }
}

/// An open SSE connection to the server's live-sync endpoint.
pub struct EventStream {
    resp: reqwest::Response,
    parser: SseParser,
    queue: VecDeque<SyncEvent>,
}

impl EventStream {
    /// The next `ready` / `update` event. Keepalives and unrecognised or
    /// malformed frames are skipped. `Ok(None)` means the server closed the
    /// stream; an `Err` (including an idle read timeout) means reconnect.
    pub async fn next_event(&mut self) -> Result<Option<SyncEvent>> {
        loop {
            if let Some(ev) = self.queue.pop_front() {
                return Ok(Some(ev));
            }
            match self.resp.chunk().await? {
                None => return Ok(None),
                Some(bytes) => {
                    for frame in self.parser.feed(&bytes) {
                        if let Some(ev) = SyncEvent::from_frame(&frame) {
                            self.queue.push_back(ev);
                        }
                    }
                }
            }
        }
    }
}

enum PushOutcome {
    Ok(PushResponse),
    Conflict,
}

/// Thin HTTP client for one vault on one server.
#[derive(Clone)]
pub struct SyncClient {
    base_url: String,
    token: String,
    http: reqwest::Client,
}

impl std::fmt::Debug for SyncClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncClient")
            .field("base_url", &self.base_url)
            .field("token", &"<redacted>")
            .finish()
    }
}

impl SyncClient {
    pub fn new(base_url: &str, token: &str) -> Result<Self> {
        let base_url = base_url.trim().trim_end_matches('/').to_string();
        validate_server_url(&base_url)?;
        let token = sanitize_sync_token(token)?;
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .connect_timeout(std::time::Duration::from_secs(8))
            .user_agent(concat!("rcontact/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            base_url,
            token,
            http,
        })
    }

    pub fn from_config(cfg: &SyncConfig) -> Result<Self> {
        Self::new(&cfg.server_url, &cfg.token)
    }

    pub async fn health(&self) -> Result<bool> {
        Ok(self
            .http
            .get(format!("{}/health", self.base_url))
            .send()
            .await?
            .status()
            .is_success())
    }

    pub async fn pull(&self, vault_id: &str, since: i64) -> Result<PullResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .get(format!("{}/v1/vaults/{}/pull", self.base_url, vault_id))
            .query(&[("since", since)])
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    async fn push(&self, vault_id: &str, req: &PushRequest) -> Result<PushOutcome> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .post(format!("{}/v1/vaults/{}/push", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::CONFLICT {
            return Ok(PushOutcome::Conflict);
        }
        Ok(PushOutcome::Ok(check(resp).await?.json().await?))
    }

    /// Open the live-sync event stream (`GET /v1/vaults/{id}/events`, SSE).
    ///
    /// No overall request timeout (the stream is meant to stay open), but a
    /// connect timeout and a per-read idle timeout of `idle`: the server sends
    /// a keepalive comment about every 25 s, so a quiet connection that goes
    /// longer than that is dead and the caller should reconnect.
    pub async fn open_events(
        &self,
        vault_id: &str,
        idle: std::time::Duration,
    ) -> std::result::Result<EventStream, EventsError> {
        check_vault_id(vault_id).map_err(EventsError::Other)?;
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .read_timeout(idle)
            .user_agent(concat!("rcontact/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| EventsError::Other(e.into()))?;
        let resp = http
            .get(format!("{}/v1/vaults/{}/events", self.base_url, vault_id))
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .header(reqwest::header::CACHE_CONTROL, "no-cache")
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| EventsError::Other(e.into()))?;
        let status = resp.status();
        match status.as_u16() {
            404 | 405 => Err(EventsError::Unsupported),
            401 => Err(EventsError::Unauthorized),
            403 | 410 => {
                let err = access_error_from_response(resp).await;
                match err {
                    Error::TokenRevoked => Err(EventsError::TokenRevoked),
                    Error::VaultWiped { .. } => Err(EventsError::VaultWiped),
                    // 403 without `token_revoked` is treated as unauthorized
                    // (older servers / member calling an owner route).
                    _ if status.as_u16() == 403 => Err(EventsError::Unauthorized),
                    other => Err(EventsError::Other(other)),
                }
            }
            _ if status.is_success() => Ok(EventStream {
                resp,
                parser: SseParser::new(),
                queue: VecDeque::new(),
            }),
            _ => Err(EventsError::Other(Error::Sync(format!(
                "events: server error {status}"
            )))),
        }
    }

    /// Cheap role / revoke / wipe check-in. Older servers without `/status`
    /// answer 404; callers treat that as "keep the stored role".
    pub async fn status(&self, vault_id: &str) -> Result<VaultStatusResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .get(format!("{}/v1/vaults/{}/status", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Err(Error::Sync("status endpoint not available".into()));
        }
        check(resp).await?.json().await.map_err(Into::into)
    }

    /// `POST /v1/vaults` with this client's bearer token treated as a creator token.
    pub async fn create_vault(&self, req: &CreateVaultRequest) -> Result<CreateVaultResponse> {
        let resp = self
            .http
            .post(format!("{}/v1/vaults", self.base_url))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        let status = resp.status();
        if status.as_u16() != 201 && !status.is_success() {
            return Err(error_from_response(resp).await);
        }
        check(resp).await?.json().await.map_err(Into::into)
    }

    pub async fn create_invite(
        &self,
        vault_id: &str,
        req: &CreateInviteRequest,
    ) -> Result<CreateInviteResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .post(format!("{}/v1/vaults/{}/invites", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    pub async fn list_invites(&self, vault_id: &str) -> Result<ListInvitesResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .get(format!("{}/v1/vaults/{}/invites", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    pub async fn revoke_invite(&self, vault_id: &str, invite_id: &str) -> Result<()> {
        check_vault_id(vault_id)?;
        check_vault_id(invite_id)?;
        let resp = self
            .http
            .post(format!(
                "{}/v1/vaults/{}/invites/{}/revoke",
                self.base_url, vault_id, invite_id
            ))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?;
        Ok(())
    }

    pub async fn mint_member_token(
        &self,
        vault_id: &str,
        req: &MintMemberRequest,
    ) -> Result<MintMemberResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .post(format!("{}/v1/vaults/{}/tokens", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .json(req)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    pub async fn list_tokens(&self, vault_id: &str) -> Result<ListTokensResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .get(format!("{}/v1/vaults/{}/tokens", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    pub async fn revoke_token(&self, vault_id: &str, token_id: &str) -> Result<()> {
        check_vault_id(vault_id)?;
        check_vault_id(token_id)?;
        let resp = self
            .http
            .post(format!(
                "{}/v1/vaults/{}/tokens/{}/revoke",
                self.base_url, vault_id, token_id
            ))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?;
        Ok(())
    }

    /// Owner wipe: purge the vault on the server for every client.
    pub async fn wipe_vault(&self, vault_id: &str) -> Result<WipeVaultResponse> {
        check_vault_id(vault_id)?;
        let resp = self
            .http
            .delete(format!("{}/v1/vaults/{}", self.base_url, vault_id))
            .bearer_auth(&self.token)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    /// Redeem a `rvault-join:v1:…` member invite. No bearer token is sent.
    pub async fn redeem_invite(
        base_url: &str,
        code: &str,
        label: Option<&str>,
    ) -> Result<RedeemInviteResponse> {
        let client = Self::new(base_url, "redeem")?;
        let body = RedeemInviteRequest {
            code: code.to_string(),
            label: label.map(str::to_string),
        };
        let resp = client
            .http
            .post(format!("{}/v1/invites/redeem", client.base_url))
            .json(&body)
            .send()
            .await?;
        check(resp).await?.json().await.map_err(Into::into)
    }

    /// Download the password-wrapped key bundle for `vault_id` (to join on a new device).
    pub async fn fetch_key_bundle(&self, vault_id: &str) -> Result<KeyBundle> {
        let mut since = 0;
        let mut found = None;
        loop {
            let page = self.pull(vault_id, since).await?;
            for s in &page.envelopes {
                if s.envelope.record_id == KEYRING_RECORD_ID {
                    let bytes = crypto::unb64(&s.envelope.ciphertext)?;
                    found = Some(serde_json::from_slice::<KeyBundle>(&bytes)?);
                }
            }
            since = page
                .latest_seq
                .max(page.envelopes.last().map(|e| e.seq).unwrap_or(since));
            if !page.has_more {
                break;
            }
        }
        found.ok_or_else(|| Error::Sync("vault not found on server (no key bundle)".into()))
    }
}

/// `true` for `http://` URLs whose host is loopback, a private LAN address,
/// Tailscale's CGNAT range or an mDNS `.local` name. Parsed with a real URL
/// parser so tricks like `http://127.0.0.1@evil.example`, `http://10.evil.example`
/// or `http://192.168.evil.example` are **not** treated as local.
fn is_local_http(url: &str) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    if u.scheme() != "http" {
        return false;
    }
    let local_v4 = |ip: Ipv4Addr| {
        let o = ip.octets();
        ip.is_loopback()
            || ip.is_private()
            // Tailscale / CGNAT 100.64.0.0/10 only (not all of 100.0.0.0/8).
            || (o[0] == 100 && (64..=127).contains(&o[1]))
    };
    let local_v6 = |ip: Ipv6Addr| {
        ip.is_loopback()
            || (ip.segments()[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
            || ip.to_ipv4_mapped().is_some_and(local_v4)
    };
    match u.host() {
        Some(url::Host::Ipv4(ip)) => local_v4(ip),
        Some(url::Host::Ipv6(ip)) => local_v6(ip),
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local")
        }
        None => false,
    }
}

/// Server URL rules: `https://` (or local `http://`), a host, and no embedded
/// `user:password@` credentials.
pub fn validate_server_url(url: &str) -> Result<()> {
    let parsed = url::Url::parse(url)
        .map_err(|_| Error::Sync("that doesn't look like a valid server URL".into()))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Sync(
            "server URL must not contain a user name or password".into(),
        ));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(Error::Sync("server URL has no host".into()));
    }
    if parsed.scheme() == "https" || is_local_http(url) {
        Ok(())
    } else {
        Err(Error::Sync(
            "server URL must use https:// (plain http is only allowed for localhost / LAN testing)"
                .into(),
        ))
    }
}

/// Clean up a sync token that was copied/pasted by hand.
///
/// Strips *all* ASCII whitespace (so trailing newlines and tokens that were
/// line-wrapped by a terminal both work), then rejects an empty token or one
/// with anything other than visible ASCII (e.g. copied box-drawing borders),
/// so the HTTP layer never has to fail with a cryptic "builder error".
pub fn sanitize_sync_token(raw: &str) -> Result<String> {
    let token: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if token.is_empty() {
        return Err(Error::Sync("Sync token is empty".into()));
    }
    if !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::Sync(
            "Invalid sync token: contains unsupported characters (check for copied terminal border characters)"
                .into(),
        ));
    }
    Ok(token)
}

/// Vault ids are UUIDs; never splice anything else into a request path.
pub fn valid_vault_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn check_vault_id(id: &str) -> Result<()> {
    if valid_vault_id(id) {
        Ok(())
    } else {
        Err(Error::Invalid("invalid vault id".into()))
    }
}

async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    Err(error_from_response(resp).await)
}

async fn error_from_response(resp: reqwest::Response) -> Error {
    let status = resp.status();
    let body = resp.json::<ErrorResponse>().await.ok();
    classify_http_error(status.as_u16(), body.as_ref())
}

async fn access_error_from_response(resp: reqwest::Response) -> Error {
    error_from_response(resp).await
}

/// Map an HTTP status + body to a client error.
///
/// Only **403** with `error == "token_revoked"` and **410** with
/// `error == "vault_wiped"` are access-loss signals. A generic 401, a 403
/// without that body, or a network failure must never wipe a local vault.
pub fn classify_http_error(status: u16, body: Option<&ErrorResponse>) -> Error {
    let code = body.map(|b| b.error.as_str()).unwrap_or("");
    if status == 403 && code == "token_revoked" {
        return Error::TokenRevoked;
    }
    if status == 410 && code == "vault_wiped" {
        return Error::VaultWiped {
            vault_id: body.and_then(|b| b.vault_id.clone()),
            wiped_at: body.and_then(|b| b.wiped_at),
        };
    }
    let msg = body.map(|b| b.error.clone()).unwrap_or_default();
    match status {
        401 | 403 => Error::Sync(format!("server rejected the sync token ({status})")),
        _ => Error::Sync(format!("server error {status}: {msg}")),
    }
}

// ------------------------------------------------------------------ invite codes

/// Prefix of a one-step invite code (`rvault-invite:v1:<base64url JSON>`).
pub const INVITE_PREFIX: &str = "rvault-invite:v1:";
/// Prefix of a vault-owner member join code (`rvault-join:v1:<hex>`).
pub const JOIN_PREFIX: &str = "rvault-join:v1:";
const MAX_INVITE_CHARS: usize = 4096;
const MAX_LABEL_CHARS: usize = 100;

#[derive(Deserialize)]
struct InviteWire {
    v: u32,
    url: String,
    vault_id: String,
    token: String,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

/// A parsed, validated invite from a rVaultSync server admin: the server URL,
/// the server-minted vault id and the token for that vault.
/// Contains a secret token — never log it.
#[derive(Clone, PartialEq, Eq, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct SyncInvite {
    pub server_url: String,
    pub vault_id: String,
    pub token: String,
    /// Optional friendly name from the admin (e.g. "Brother").
    pub label: Option<String>,
}

impl std::fmt::Debug for SyncInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncInvite")
            .field("server_url", &self.server_url)
            .field("vault_id", &self.vault_id)
            .field("token", &"<redacted>")
            .field("label", &self.label)
            .finish()
    }
}

impl SyncInvite {
    /// The sync settings this invite stands for.
    pub fn sync_config(&self) -> SyncConfig {
        SyncConfig {
            server_url: self.server_url.clone(),
            token: self.token.clone(),
        }
    }
}

/// Parse and strictly validate an invite code. Surrounding whitespace and any
/// line-wrapping inside the code (chat apps, terminals) are ignored.
pub fn parse_sync_invite(raw: &str) -> Result<SyncInvite> {
    use base64::Engine;
    let bad = |m: &str| Error::Invalid(m.into());
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err(bad("no invite code entered"));
    }
    if compact.len() > MAX_INVITE_CHARS {
        return Err(bad("that invite code is too long"));
    }
    let Some(body) = compact.strip_prefix(INVITE_PREFIX) else {
        return Err(bad(
            "that isn't an invite code (it should start with rvault-invite:v1:)",
        ));
    };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(body.trim_end_matches('='))
        .map_err(|_| bad("that invite code is damaged — copy it again in full"))?;
    let wire: InviteWire = serde_json::from_slice(&bytes)
        .map_err(|_| bad("that invite code is damaged — copy it again in full"))?;
    if wire.v != 1 {
        return Err(bad(
            "this invite uses a newer format — update rContact and try again",
        ));
    }
    if let Some(app) = wire.app.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        if !app.eq_ignore_ascii_case("rcontact") {
            let shown: String = app.chars().filter(|c| !c.is_control()).take(40).collect();
            return Err(Error::Invalid(format!(
                "This invite is for {shown}, not rContact."
            )));
        }
    }
    let server_url = wire.url.trim().trim_end_matches('/').to_string();
    validate_server_url(&server_url)?;
    let vault_id = wire.vault_id.trim().to_string();
    if !valid_vault_id(&vault_id) {
        return Err(bad("the invite has an invalid vault id"));
    }
    let token = sanitize_sync_token(&wire.token)?;
    let label = wire
        .label
        .map(|l| {
            l.chars()
                .filter(|c| !c.is_control())
                .take(MAX_LABEL_CHARS)
                .collect::<String>()
                .trim()
                .to_string()
        })
        .filter(|l| !l.is_empty());
    Ok(SyncInvite {
        server_url,
        vault_id,
        token,
        label,
    })
}

/// Normalise a member join code. Surrounding whitespace is ignored. A bare
/// 64-char hex secret is accepted and prefixed, matching the server.
pub fn normalize_join_code(raw: &str) -> Result<String> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err(Error::Invalid("no join code entered".into()));
    }
    if compact.len() > MAX_INVITE_CHARS {
        return Err(Error::Invalid("that join code is too long".into()));
    }
    if let Some(rest) = compact.strip_prefix(JOIN_PREFIX) {
        if rest.is_empty() {
            return Err(Error::Invalid("that join code is incomplete".into()));
        }
        return Ok(format!("{JOIN_PREFIX}{rest}"));
    }
    if compact.len() == 64 && compact.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!("{JOIN_PREFIX}{compact}"));
    }
    Err(Error::Invalid(
        "that isn't a member join code (it should start with rvault-join:v1:)".into(),
    ))
}

/// Create a local vault, provision it on the server with a creator token, and
/// sync. The returned vault has role [`SyncRole::Owner`].
pub async fn provision_shared_vault(
    path: impl AsRef<Path>,
    name: &str,
    password: &str,
    server_url: &str,
    creator_token: &str,
    label: Option<&str>,
) -> Result<(Vault, CreateVaultResponse, SyncReport)> {
    let path = path.as_ref();
    provision_shared_vault_with_kdf(
        path,
        name,
        password,
        server_url,
        creator_token,
        label,
        crate::crypto::KdfParams::recommended(),
    )
    .await
}

/// Same as [`provision_shared_vault`], with explicit Argon2id parameters (tests).
pub async fn provision_shared_vault_with_kdf(
    path: impl AsRef<Path>,
    name: &str,
    password: &str,
    server_url: &str,
    creator_token: &str,
    label: Option<&str>,
    kdf: crate::crypto::KdfParams,
) -> Result<(Vault, CreateVaultResponse, SyncReport)> {
    let path = path.as_ref();
    let creator = SyncClient::new(server_url, creator_token)?;
    let mut vault = Vault::create_with_kdf(path, name, password, kdf)?;
    let created = match creator
        .create_vault(&CreateVaultRequest {
            vault_id: Some(vault.vault_id().to_string()),
            label: label.map(str::to_string).filter(|s| !s.is_empty()),
        })
        .await
    {
        Ok(c) => c,
        Err(e) => {
            drop(vault);
            let _ = Vault::delete_closed_vault_file(path);
            return Err(e);
        }
    };
    if created.vault_id != vault.vault_id() {
        // Server minted a different id: adopt it the same way an admin invite does.
        let invite = SyncInvite {
            server_url: server_url.trim().trim_end_matches('/').to_string(),
            vault_id: created.vault_id.clone(),
            token: created.token.clone(),
            label: None,
        };
        if let Err(e) = vault.adopt_sync_invite(&invite, password) {
            drop(vault);
            let _ = Vault::delete_closed_vault_file(path);
            return Err(e);
        }
    } else {
        let cfg = SyncConfig {
            server_url: server_url.trim().trim_end_matches('/').to_string(),
            token: sanitize_sync_token(&created.token)?,
        };
        vault.set_sync_config(&cfg)?;
    }
    vault.set_sync_role(SyncRole::parse(&created.role))?;
    let client = SyncClient::from_config(&vault.sync_config()?.unwrap())?;
    match sync_vault(&mut vault, &client).await {
        Ok(report) => Ok((vault, created, report)),
        Err(e) => {
            drop(vault);
            let _ = Vault::delete_closed_vault_file(path);
            Err(e)
        }
    }
}

/// Redeem a member join code, download the shared vault, and store it at
/// `path` with role [`SyncRole::Member`].
pub async fn join_shared_vault(
    path: impl AsRef<Path>,
    server_url: &str,
    join_code: &str,
    password: &str,
    label: Option<&str>,
) -> Result<(Vault, RedeemInviteResponse, SyncReport)> {
    let path = path.as_ref();
    let code = normalize_join_code(join_code)?;
    let redeemed = SyncClient::redeem_invite(server_url, &code, label).await?;
    let cfg = SyncConfig {
        server_url: server_url.trim().trim_end_matches('/').to_string(),
        token: sanitize_sync_token(&redeemed.token)?,
    };
    match join_vault(path, &redeemed.vault_id, password, &cfg).await {
        Ok((mut vault, report)) => {
            vault.set_sync_role(SyncRole::Member)?;
            Ok((vault, redeemed, report))
        }
        Err(e) => Err(e),
    }
}

/// Pull → merge → push, retrying on optimistic-concurrency conflicts.
///
/// Envelopes that fail authentication / decryption are counted in
/// [`SyncReport::rejected`] and are **never skipped silently**: the stored
/// `last_seq` stops just before the first rejected envelope, so every later
/// sync pulls it again (and reports it again) until the server holds a valid
/// version of that record. Valid envelopes around it are still applied.
pub async fn sync_vault(vault: &mut Vault, client: &SyncClient) -> Result<SyncReport> {
    refresh_role(vault, client).await?;
    let report = sync_vault_inner(vault, client).await?;
    vault.set_last_sync_rejected(report.rejected)?;
    Ok(report)
}

/// Call `GET /status` and persist the returned role. Older servers without
/// `/status` (404) leave the stored role unchanged. Access-loss errors
/// (`token_revoked` / `vault_wiped`) are returned to the caller so the app
/// can wipe the local vault. Generic 401 / network errors are returned as
/// ordinary sync errors and must **not** wipe anything.
pub async fn refresh_role(vault: &mut Vault, client: &SyncClient) -> Result<Option<SyncRole>> {
    match client.status(vault.vault_id()).await {
        Ok(st) => {
            let role = SyncRole::parse(&st.role);
            vault.set_sync_role(role)?;
            Ok(Some(role))
        }
        Err(e) if e.is_access_lost() => Err(e),
        Err(Error::Sync(msg)) if msg.contains("status endpoint not available") => Ok(None),
        Err(e) => Err(e),
    }
}

async fn sync_vault_inner(vault: &mut Vault, client: &SyncClient) -> Result<SyncReport> {
    let vault_id = vault.vault_id().to_string();
    let mut report = SyncReport::default();
    // Highest server seq pulled and merged during this run (also the push
    // base: everything up to it has been looked at).
    let mut cursor = vault.last_seq()?;
    // The stored `last_seq` may not move past this: the envelope right after
    // it was rejected and has to be pulled again next time.
    let mut hold: Option<i64> = None;
    for attempt in 0..8 {
        report.retries = attempt;
        // 1. pull everything new
        loop {
            let since = cursor;
            let page = client.pull(&vault_id, since).await?;
            let envs: Vec<Envelope> = page.envelopes.iter().map(|s| s.envelope.clone()).collect();
            report.pulled += envs.len();
            let ApplyReport {
                applied,
                merged,
                conflicts,
                conflict_copies,
                rejected,
                first_rejected,
            } = vault.apply_remote(&envs)?;
            report.applied += applied;
            report.merged += merged;
            report.conflicts += conflicts;
            report.conflict_copies += conflict_copies;
            report.rejected += rejected;
            if hold.is_none() {
                if let Some(bad) = first_rejected.and_then(|i| page.envelopes.get(i)) {
                    hold = Some((bad.seq - 1).max(since));
                }
            }
            let next =
                page.envelopes
                    .last()
                    .map(|e| e.seq)
                    .unwrap_or(since)
                    .max(if page.has_more {
                        since
                    } else {
                        page.latest_seq
                    });
            cursor = next.max(since);
            let stored = hold.map_or(cursor, |h| h.min(cursor));
            vault.set_last_seq(stored)?;
            report.latest_seq = stored;
            // `cursor == since` with has_more would ask for the same page forever.
            if !page.has_more || cursor == since {
                break;
            }
        }
        // 2. push local changes
        let pending = vault.pending_envelopes()?;
        if pending.is_empty() {
            return Ok(report);
        }
        let req = PushRequest {
            base_seq: cursor,
            envelopes: pending.clone(),
        };
        match client.push(&vault_id, &req).await? {
            PushOutcome::Ok(resp) => {
                vault.mark_pushed(&pending)?;
                report.pushed += resp.accepted;
                return Ok(report);
            }
            PushOutcome::Conflict => continue, // someone pushed first: pull & merge again
        }
    }
    Err(Error::Sync(
        "too many concurrent updates, please try again".into(),
    ))
}

/// Join an existing vault on a new device: fetch the key bundle, unlock it with
/// the master password, create a local vault file and pull everything.
///
/// Fails (and removes the half-made local file) when any record from the
/// server had to be rejected, instead of "succeeding" with records missing.
pub async fn join_vault(
    path: impl AsRef<Path>,
    vault_id: &str,
    password: &str,
    cfg: &SyncConfig,
) -> Result<(Vault, SyncReport)> {
    let path = path.as_ref();
    let client = SyncClient::from_config(cfg)?;
    let cfg = &SyncConfig {
        server_url: cfg.server_url.trim().trim_end_matches('/').to_string(),
        token: sanitize_sync_token(&cfg.token)?,
    };
    let bundle = client.fetch_key_bundle(vault_id).await?;
    let mut vault = Vault::create_from_bundle(path, bundle, password)?;
    let result = match vault.set_sync_config(cfg) {
        Ok(()) => {
            // Refresh role when the server supports /status. Access-loss
            // (revoked / wiped) must fail the join; older servers keep going.
            match refresh_role(&mut vault, &client).await {
                Ok(_) => sync_vault(&mut vault, &client).await,
                Err(e) if e.is_access_lost() => Err(e),
                Err(_) => sync_vault(&mut vault, &client).await,
            }
        }
        Err(e) => Err(e),
    };
    let failure = match result {
        Ok(report) if report.rejected == 0 => return Ok((vault, report)),
        Ok(report) => Error::Sync(format!(
            "{} record(s) on the sync server could not be verified with this vault's key, so the vault was not added to this device (it would have been incomplete). Check that the server and vault are correct, then try again.",
            report.rejected
        )),
        Err(e) => e,
    };
    drop(vault);
    if Vault::delete_closed_vault_file(path).is_err() {
        let _ = std::fs::remove_file(path);
    }
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn invite_code(json: serde_json::Value) -> String {
        use base64::Engine;
        format!(
            "{INVITE_PREFIX}{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json.to_string())
        )
    }

    fn good_invite() -> serde_json::Value {
        serde_json::json!({
            "v": 1,
            "url": "https://sync.example.com/",
            "vault_id": "550e8400-e29b-41d4-a716-446655440000",
            "token": HEX,
            "app": "rcontact",
            "label": "Brother"
        })
    }

    #[test]
    fn invite_parses_with_and_without_optional_fields() {
        let i = parse_sync_invite(&invite_code(good_invite())).unwrap();
        assert_eq!(i.server_url, "https://sync.example.com");
        assert_eq!(i.vault_id, "550e8400-e29b-41d4-a716-446655440000");
        assert_eq!(i.token, HEX);
        assert_eq!(i.label.as_deref(), Some("Brother"));
        assert_eq!(i.sync_config().server_url, "https://sync.example.com");

        let mut j = good_invite();
        j.as_object_mut().unwrap().remove("app");
        j.as_object_mut().unwrap().remove("label");
        let i = parse_sync_invite(&invite_code(j)).unwrap();
        assert_eq!(i.label, None);

        // app is matched case-insensitively
        let mut j = good_invite();
        j["app"] = "RContact".into();
        assert!(parse_sync_invite(&invite_code(j)).is_ok());
        // loopback http is fine for local development
        let mut j = good_invite();
        j["url"] = "http://127.0.0.1:8080".into();
        assert!(parse_sync_invite(&invite_code(j)).is_ok());
        let mut j = good_invite();
        j["url"] = "http://localhost:8080/".into();
        assert!(parse_sync_invite(&invite_code(j)).is_ok());
    }

    #[test]
    fn invite_ignores_whitespace_and_wrapping() {
        let code = invite_code(good_invite());
        let wrapped = format!("  \n{}\r\n{}\n ", &code[..30], &code[30..]);
        assert_eq!(
            parse_sync_invite(&wrapped).unwrap(),
            parse_sync_invite(&code).unwrap()
        );
    }

    #[test]
    fn invite_rejects_other_apps_with_a_friendly_message() {
        let mut j = good_invite();
        j["app"] = "rvaultwiki".into();
        let e = parse_sync_invite(&invite_code(j)).unwrap_err().to_string();
        assert!(
            e.contains("This invite is for rvaultwiki, not rContact."),
            "{e}"
        );
    }

    #[test]
    fn invite_rejects_bad_input() {
        let mut cases: Vec<String> = vec![
            String::new(),
            "   ".into(),
            "hello".into(),
            "rvault-invite:v2:abcd".into(),
            "rvault-invite:v1:!!!not base64!!!".into(),
            invite_code(serde_json::json!("just a string")),
            format!("{INVITE_PREFIX}{}", "A".repeat(5000)),
        ];
        // not JSON at all
        {
            use base64::Engine;
            cases.push(format!(
                "{INVITE_PREFIX}{}",
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("not json")
            ));
        }
        for (field, value) in [
            ("v", serde_json::json!(2)),
            ("url", "http://sync.example.com".into()), // plain http, not local
            ("url", "ftp://sync.example.com".into()),
            ("url", "https://user:pw@sync.example.com".into()),
            ("url", "".into()),
            ("vault_id", "".into()),
            ("vault_id", "../etc/passwd".into()),
            ("token", "".into()),
            ("token", "   ".into()),
        ] {
            let mut j = good_invite();
            j[field] = value;
            cases.push(invite_code(j));
        }
        for missing in ["url", "vault_id", "token", "v"] {
            let mut j = good_invite();
            j.as_object_mut().unwrap().remove(missing);
            cases.push(invite_code(j));
        }
        for c in cases {
            let shown: String = c.chars().take(60).collect();
            assert!(parse_sync_invite(&c).is_err(), "should reject {shown:?}");
        }
    }

    #[test]
    fn invite_debug_never_shows_the_token() {
        let i = parse_sync_invite(&invite_code(good_invite())).unwrap();
        assert!(!format!("{i:?}").contains(HEX));
    }

    #[test]
    fn sanitize_token_strips_whitespace() {
        assert_eq!(sanitize_sync_token(&format!("{HEX}\n")).unwrap(), HEX);
        assert_eq!(sanitize_sync_token(&format!("{HEX}\r\n")).unwrap(), HEX);
        assert_eq!(sanitize_sync_token(&format!("  {HEX}  ")).unwrap(), HEX);
        assert_eq!(sanitize_sync_token(&format!("\t{HEX}\t")).unwrap(), HEX);
        // wrapped across two lines by a terminal
        let wrapped = format!("{}\n{}", &HEX[..32], &HEX[32..]);
        assert_eq!(sanitize_sync_token(&wrapped).unwrap(), HEX);
        let wrapped_crlf = format!("{}\r\n{}\r\n", &HEX[..40], &HEX[40..]);
        assert_eq!(sanitize_sync_token(&wrapped_crlf).unwrap(), HEX);
    }

    #[test]
    fn sanitize_token_rejects_empty() {
        for raw in ["", "   ", "\n", " \r\n\t "] {
            let e = sanitize_sync_token(raw).unwrap_err().to_string();
            assert!(e.contains("Sync token is empty"), "{e}");
        }
    }

    #[test]
    fn sanitize_token_rejects_unsupported_characters() {
        for raw in [
            format!("│ {HEX} │"),
            format!("{HEX}\u{7}"),
            "tökén".to_string(),
        ] {
            let e = sanitize_sync_token(&raw).unwrap_err().to_string();
            assert!(e.contains("unsupported characters"), "{e}");
        }
    }

    #[test]
    fn client_new_accepts_messy_token_and_rejects_bad_ones() {
        assert!(SyncClient::new("https://sync.example.com", &format!("{HEX}\n")).is_ok());
        assert!(SyncClient::new("https://sync.example.com", "").is_err());
        assert!(SyncClient::new("https://sync.example.com", "│abc│").is_err());
    }

    #[test]
    fn https_required_except_lan() {
        assert!(SyncClient::new("https://sync.example.com", "t").is_ok());
        assert!(SyncClient::new("http://127.0.0.1:8787", "t").is_ok());
        assert!(SyncClient::new("http://192.168.1.10:8787", "t").is_ok());
        assert!(SyncClient::new("http://sync.example.com", "t").is_err());
    }

    #[test]
    fn local_http_cannot_be_spoofed_by_hostnames_or_userinfo() {
        for ok in [
            "http://localhost:8787",
            "http://127.0.0.1",
            "http://10.0.0.5:8787",
            "http://172.16.0.1",
            "http://172.31.255.1",
            "http://192.168.1.10",
            "http://100.64.0.1",
            "http://100.127.1.1",
            "http://[::1]:8787",
            "http://[fd12:3456::1]",
            "http://nas.local:8787",
        ] {
            assert!(SyncClient::new(ok, "t").is_ok(), "{ok} should be allowed");
        }
        for bad in [
            "http://127.0.0.1@evil.example",
            "http://127.evil.example",
            "http://10.evil.example",
            "http://192.168.evil.example",
            "http://172.20.evil.example",
            "http://100.1.2.3",  // public, outside 100.64/10
            "http://172.32.0.1", // public
            "http://8.8.8.8",
            "http://evil.example/127.0.0.1",
            "https://user:pw@sync.example.com",
            "ftp://127.0.0.1",
            "not a url",
        ] {
            assert!(
                SyncClient::new(bad, "t").is_err(),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn vault_ids_are_validated_before_building_urls() {
        assert!(valid_vault_id("3f2b6c1e-0000-4000-8000-000000000000"));
        for bad in [
            "",
            "../admin",
            "a/b",
            "a?b=c",
            "a#b",
            "a b",
            &"x".repeat(129),
        ] {
            assert!(!valid_vault_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn classify_only_explicit_revoke_and_wipe() {
        let revoked = ErrorResponse {
            error: "token_revoked".into(),
            latest_seq: None,
            message: Some("this vault sync token has been revoked".into()),
            vault_id: None,
            wiped_at: None,
        };
        assert!(classify_http_error(403, Some(&revoked)).is_access_lost());
        let wiped = ErrorResponse {
            error: "vault_wiped".into(),
            latest_seq: None,
            message: None,
            vault_id: Some("v".into()),
            wiped_at: Some(1),
        };
        assert!(classify_http_error(410, Some(&wiped)).is_access_lost());
        let unauth = ErrorResponse {
            error: "unauthorized".into(),
            latest_seq: None,
            message: None,
            vault_id: None,
            wiped_at: None,
        };
        assert!(!classify_http_error(401, Some(&unauth)).is_access_lost());
        assert!(!classify_http_error(403, Some(&unauth)).is_access_lost());
        assert!(!classify_http_error(403, None).is_access_lost());
        assert!(!classify_http_error(500, None).is_access_lost());
    }

    #[test]
    fn join_code_normalises_prefix_and_bare_hex() {
        let hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            normalize_join_code(&format!("  {JOIN_PREFIX}{hex}\n")).unwrap(),
            format!("{JOIN_PREFIX}{hex}")
        );
        assert_eq!(
            normalize_join_code(hex).unwrap(),
            format!("{JOIN_PREFIX}{hex}")
        );
        assert!(normalize_join_code("rvault-invite:v1:abcd").is_err());
        assert!(normalize_join_code("").is_err());
    }

    #[test]
    fn envelope_wire_format() {
        let s = StoredEnvelope {
            seq: 3,
            envelope: Envelope {
                record_id: "r".into(),
                device_id: "d".into(),
                updated_at: 9,
                deleted: false,
                ciphertext: "AA==".into(),
            },
        };
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["seq"], 3);
        assert_eq!(j["record_id"], "r");
        assert_eq!(serde_json::from_value::<StoredEnvelope>(j).unwrap(), s);
    }
}
