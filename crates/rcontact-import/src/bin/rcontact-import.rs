//! `rcontact-import` — convert a METZ Phones Pro v8 `.MDB` into an encrypted rContact vault.
//!
//! Prints ONLY non-sensitive counts. Never prints names, notes or passwords.
//!
//! ```text
//! rcontact-import --mdb "Home.MDB" --vault home.vault --name "Home"
//! RCONTACT_VAULT_PASSWORD=... rcontact-import --csv-dir ./export --vault test.vault --name Test
//! rcontact-import --mdb Office.MDB --inspect
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Parser};
use rcontact_core::{crypto::KdfParams, Vault};
use rcontact_import::{convert, import_into_vault, inspect, read_csv_dir, read_mdb};
use zeroize::Zeroizing;

#[derive(Parser, Debug)]
#[command(
    name = "rcontact-import",
    version,
    about = "Import METZ Phones Pro v8.00 databases into encrypted rContact vaults"
)]
#[command(group(ArgGroup::new("source").required(true).args(["mdb", "csv_dir"])))]
struct Args {
    /// METZ Phones Pro .MDB file (needs mdbtools' `mdb-export`).
    #[arg(long)]
    mdb: Option<PathBuf>,
    /// Directory with main.csv, metatable.csv, metavalues.csv, contacts.csv, status.csv.
    #[arg(long)]
    csv_dir: Option<PathBuf>,
    /// Output vault file (e.g. home.vault).
    #[arg(long, required_unless_present = "inspect")]
    vault: Option<PathBuf>,
    /// Vault display name (defaults to the source file name).
    #[arg(long)]
    name: Option<String>,
    /// Add into an existing vault instead of creating a new one.
    #[arg(long)]
    append: bool,
    /// Import even if status.signature/version are not METZPHO/800.
    #[arg(long)]
    force: bool,
    /// Only print table structure counts (no data, no vault written).
    #[arg(long)]
    inspect: bool,
    /// Weak KDF parameters — for automated tests only.
    #[arg(long, hide = true)]
    insecure_fast_kdf: bool,
}

fn read_password(confirm: bool) -> Result<Zeroizing<String>, String> {
    if let Ok(p) = std::env::var("RCONTACT_VAULT_PASSWORD") {
        if !p.is_empty() {
            return Ok(Zeroizing::new(p));
        }
    }
    let p =
        Zeroizing::new(rpassword::prompt_password("Master password: ").map_err(|e| e.to_string())?);
    if confirm {
        let p2 = Zeroizing::new(
            rpassword::prompt_password("Repeat master password: ").map_err(|e| e.to_string())?,
        );
        if *p != *p2 {
            return Err("passwords do not match".into());
        }
    }
    if p.chars().count() < 8 {
        return Err("please use a master password of at least 8 characters".into());
    }
    Ok(p)
}

fn run(args: Args) -> Result<(), String> {
    let (raw, source_name) = if let Some(mdb) = &args.mdb {
        let stem = mdb
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("METZ")
            .to_string();
        (read_mdb(mdb).map_err(|e| e.to_string())?, stem)
    } else {
        let dir = args
            .csv_dir
            .as_ref()
            .ok_or("pass --mdb <file> or --csv-dir <folder>")?;
        let stem = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("METZ")
            .to_string();
        (read_csv_dir(dir).map_err(|e| e.to_string())?, stem)
    };

    if args.inspect {
        print!("{}", inspect(&raw));
        return Ok(());
    }

    let result = convert(&raw, &source_name, args.force).map_err(|e| e.to_string())?;
    drop(raw);
    let vault_path = args
        .vault
        .clone()
        .ok_or("--vault <file> is required unless --inspect is used")?;
    let name = args.name.clone().unwrap_or(source_name);

    let mut vault = if args.append {
        let pw = read_password(false)?;
        Vault::open(&vault_path, &pw).map_err(|e| e.to_string())?
    } else {
        if vault_path.exists() {
            return Err(format!(
                "{} already exists (use --append to add to it)",
                vault_path.display()
            ));
        }
        let pw = read_password(true)?;
        let kdf = if args.insecure_fast_kdf {
            KdfParams::insecure_for_tests()
        } else {
            KdfParams::recommended()
        };
        Vault::create_with_kdf(&vault_path, &name, &pw, kdf).map_err(|e| e.to_string())?
    };
    let stats = import_into_vault(&mut vault, result, Some(&name)).map_err(|e| e.to_string())?;

    println!("Imported into encrypted vault: {}", vault_path.display());
    println!("  source            {} v{}", stats.signature, stats.version);
    println!("  contacts          {}", stats.contacts);
    println!("  categories        {}", stats.categories);
    println!("  phone numbers     {}", stats.phones);
    println!("  email addresses   {}", stats.emails);
    println!("  extra addresses   {}", stats.addresses);
    println!("  dates             {}", stats.dates);
    println!("  web sites         {}", stats.websites);
    println!("  other fields      {}", stats.extra_fields);
    println!("  call log entries  {}", stats.call_log_entries);
    println!("  orphaned rows     {}", stats.orphaned_rows);
    println!("  duplicates skipped {}", stats.duplicates_skipped);
    println!(
        "  notes flagged as containing passwords: {} ({} suggested logins)",
        stats.flagged_notes, stats.suggested_logins
    );
    println!(
        "Open the vault in rContact and use the Logins tab to move them into secure login entries."
    );
    Ok(())
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
