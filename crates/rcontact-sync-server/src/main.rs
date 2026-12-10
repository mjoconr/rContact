//! `rcontact-sync-server` binary.
//!
//! ```text
//! # Serve (default when no subcommand is given — what systemd runs):
//! RCONTACT_SYNC_TOKEN=$(openssl rand -hex 32) \
//!   rcontact-sync-server --db /var/lib/rcontact/sync.sqlite --bind 127.0.0.1:8787
//!
//! # Administer over SSH (no web admin surface at all):
//! sudo -u rcontact rcontact-sync-server admin
//! sudo -u rcontact rcontact-sync-server token create <vault_id> --label "Laptop"
//! ```
//! Put it behind HTTPS (Caddy / nginx / Tailscale) — see README.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use rcontact_sync_server::{open_db, open_existing_db, serve, state, store, AuthConfig};
use tracing_subscriber::EnvFilter;

mod cli;
mod tui;

/// Default database for `serve` when neither `--db` nor `RCONTACT_SYNC_DB` is set.
const SERVE_DEFAULT_DB: &str = "rcontact-sync.sqlite";
/// The documented systemd location (README / `sync.env`).
const SYSTEM_DB: &str = "/var/lib/rcontact/sync.sqlite";
/// The documented systemd environment file.
const SYSTEM_ENV: &str = "/etc/rcontact/sync.env";

#[derive(Parser, Debug)]
#[command(
    name = "rcontact-sync-server",
    version,
    about = "Zero-knowledge sync server for rContact vaults",
    long_about = "Zero-knowledge sync server for rContact vaults.\n\n\
        With no subcommand it serves the HTTP sync API (same as `serve`).\n\
        Administration (vaults, per-vault tokens) is SSH-only: run `admin` for the\n\
        interactive TUI, or the `vault` / `token` subcommands.",
    after_help = "Examples:\n  \
        rcontact-sync-server --db /var/lib/rcontact/sync.sqlite      # serve\n  \
        sudo -u rcontact rcontact-sync-server admin                  # interactive TUI\n  \
        sudo -u rcontact rcontact-sync-server vault list\n  \
        sudo -u rcontact rcontact-sync-server token create <vault_id> --label \"Laptop\"\n  \
        sudo -u rcontact rcontact-sync-server token rotate <vault_id>\n  \
        sudo -u rcontact rcontact-sync-server token revoke <token_id>"
)]
struct Cli {
    /// SQLite database file. Admin commands fall back to RCONTACT_SYNC_DB in
    /// /etc/rcontact/sync.env, then /var/lib/rcontact/sync.sqlite.
    #[arg(long, env = "RCONTACT_SYNC_DB", global = true)]
    db: Option<PathBuf>,
    #[command(flatten)]
    serve: ServeArgs,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Args, Debug, Clone)]
struct ServeArgs {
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

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Serve the HTTP sync API (the default when no subcommand is given).
    Serve(ServeArgs),
    /// Interactive terminal UI for vaults and per-vault tokens (run over SSH).
    Admin,
    /// Inspect or delete vaults stored on this server.
    #[command(subcommand)]
    Vault(VaultCmd),
    /// Manage per-vault Bearer tokens (stored only as SHA-256 hashes).
    #[command(subcommand)]
    Token(TokenCmd),
}

#[derive(Subcommand, Debug)]
pub enum VaultCmd {
    /// List vaults: records, tombstones, size, last update, active tokens.
    List,
    /// Delete a vault's encrypted records and all of its tokens.
    Delete {
        vault_id: String,
        /// Required: confirm the deletion.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum TokenCmd {
    /// List tokens (never shows token values — only ids and metadata).
    List {
        /// Only tokens for this vault.
        #[arg(long)]
        vault: Option<String>,
    },
    /// Issue a new token for a vault. The token is printed once on stdout.
    Create {
        vault_id: String,
        /// Who/what uses it, e.g. "Laptop" or "iPhone".
        #[arg(long, default_value = "")]
        label: String,
    },
    /// Revoke all active tokens of a vault and issue a fresh one (printed once).
    Rotate {
        vault_id: String,
        /// Label for the new token (default: the previous token's label).
        #[arg(long)]
        label: Option<String>,
    },
    /// Revoke one token by its id (see `token list`).
    Revoke { token_id: String },
}

/// Database for admin commands: `--db` / `RCONTACT_SYNC_DB`, else the
/// `RCONTACT_SYNC_DB` line in /etc/rcontact/sync.env (when readable, e.g. as
/// root), else /var/lib/rcontact/sync.sqlite if it exists, else the serve default.
fn admin_db(flag: Option<PathBuf>) -> PathBuf {
    if let Some(p) = flag {
        return p;
    }
    if let Some(p) = std::fs::read_to_string(SYSTEM_ENV)
        .ok()
        .and_then(|s| db_from_env_file(&s))
    {
        return p;
    }
    if Path::new(SYSTEM_DB).is_file() {
        return PathBuf::from(SYSTEM_DB);
    }
    PathBuf::from(SERVE_DEFAULT_DB)
}

fn db_from_env_file(contents: &str) -> Option<PathBuf> {
    contents.lines().find_map(|l| {
        let l = l.trim();
        let v = l
            .strip_prefix("export ")
            .unwrap_or(l)
            .strip_prefix("RCONTACT_SYNC_DB=")?;
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
        (!v.is_empty()).then(|| PathBuf::from(v))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        None => run_serve(cli.db, cli.serve),
        Some(Cmd::Serve(args)) => run_serve(cli.db, args),
        Some(Cmd::Admin) => {
            let db = admin_db(cli.db);
            open_existing_db(&db)
                .and_then(|conn| tui::run(conn, &db).map_err(|e| format!("terminal error: {e}")))
        }
        Some(Cmd::Vault(c)) => {
            let db = admin_db(cli.db);
            open_existing_db(&db).and_then(|mut conn| cli::vault(&mut conn, c))
        }
        Some(Cmd::Token(c)) => {
            let db = admin_db(cli.db);
            open_existing_db(&db).and_then(|mut conn| cli::token(&mut conn, c))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_serve(db: Option<PathBuf>, args: ServeArgs) -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let db = db.unwrap_or_else(|| PathBuf::from(SERVE_DEFAULT_DB));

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

    let conn = open_db(&db).map_err(|e| format!("cannot open {}: {e}", db.display()))?;
    let db_tokens = store::active_token_count(&conn).map_err(|e| e.to_string())?;
    if auth.is_empty() && db_tokens == 0 {
        tracing::warn!(
            "no tokens configured yet: every request will be rejected until you run \
             `rcontact-sync-server token create <vault_id>` (or set RCONTACT_SYNC_TOKENS)"
        );
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind(&args.bind)
            .await
            .map_err(|e| format!("cannot bind {}: {e}", args.bind))?;
        tracing::info!(
            "rcontact-sync-server listening on {} (db: {}, {} active db token(s))",
            listener.local_addr().map_err(|e| e.to_string())?,
            db.display(),
            db_tokens
        );
        tokio::select! {
            r = serve(listener, state(conn, auth)) => r.map_err(|e| e.to_string())?,
            _ = tokio::signal::ctrl_c() => tracing::info!("shutting down"),
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_subcommand_means_serve() {
        let c = Cli::try_parse_from(["x", "--db", "a.sqlite", "--bind", "0.0.0.0:1"]).unwrap();
        assert!(c.cmd.is_none());
        assert_eq!(c.serve.bind, "0.0.0.0:1");
        let c = Cli::try_parse_from(["x", "token", "list", "--db", "b.sqlite"]).unwrap();
        assert_eq!(c.db, Some(PathBuf::from("b.sqlite")));
    }

    #[test]
    fn env_file_db_parsing() {
        assert_eq!(
            db_from_env_file(
                "# c\nRCONTACT_SYNC_BIND=x\nRCONTACT_SYNC_DB=/var/lib/rcontact/s.sqlite\n"
            ),
            Some(PathBuf::from("/var/lib/rcontact/s.sqlite"))
        );
        assert_eq!(
            db_from_env_file("export RCONTACT_SYNC_DB=\"/d b\"\n"),
            Some(PathBuf::from("/d b"))
        );
        assert_eq!(db_from_env_file("RCONTACT_SYNC_TOKEN=abc\n"), None);
    }
}
