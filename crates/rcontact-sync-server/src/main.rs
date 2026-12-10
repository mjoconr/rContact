//! `rcontact-sync-server` binary.
//!
//! ```text
//! RCONTACT_SYNC_TOKEN=$(openssl rand -hex 32) \
//!   rcontact-sync-server --db /var/lib/rcontact/sync.sqlite --bind 127.0.0.1:8787
//! ```
//! Put it behind HTTPS (Caddy / nginx / Tailscale) — see README.

use std::path::PathBuf;

use clap::Parser;
use rcontact_sync_server::{open_db, serve, state, AuthConfig};
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "rcontact-sync-server",
    version,
    about = "Zero-knowledge sync server for rContact vaults"
)]
struct Args {
    /// SQLite database file for encrypted envelopes.
    #[arg(long, env = "RCONTACT_SYNC_DB", default_value = "rcontact-sync.sqlite")]
    db: PathBuf,
    /// Address to listen on. Keep 127.0.0.1 and put a TLS reverse proxy in front.
    #[arg(long, env = "RCONTACT_SYNC_BIND", default_value = "127.0.0.1:8787")]
    bind: String,
    /// Token accepted for ALL vaults (min 16 chars). Prefer the env var over the flag.
    #[arg(long, env = "RCONTACT_SYNC_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// Per-vault tokens: "vault_id=token,vault_id2=token2".
    #[arg(long, env = "RCONTACT_SYNC_TOKENS", hide_env_values = true)]
    vault_tokens: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();

    let mut auth = AuthConfig::default();
    if let Some(t) = &args.token {
        if t.len() < 16 {
            return Err("RCONTACT_SYNC_TOKEN must be at least 16 characters".into());
        }
        auth = auth.with_global_token(t);
    }
    if let Some(spec) = &args.vault_tokens {
        auth = auth.parse_vault_tokens(spec)?;
    }
    if auth.is_empty() {
        return Err("no tokens configured: set RCONTACT_SYNC_TOKEN or RCONTACT_SYNC_TOKENS".into());
    }

    let conn = open_db(&args.db)?;
    let listener = tokio::net::TcpListener::bind(&args.bind).await?;
    tracing::info!(
        "rcontact-sync-server listening on {} (db: {})",
        listener.local_addr()?,
        args.db.display()
    );
    tokio::select! {
        r = serve(listener, state(conn, auth)) => r?,
        _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
    }
    Ok(())
}
