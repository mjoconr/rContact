//! Bulk contact export (JSON, CSV, vCard).
//!
//! Member-role vaults refuse every bulk export. When a Personal / owner vault
//! is exported, contacts that live in a linked **member** vault are left out
//! so a shared address book cannot be copied off the device through the
//! combined list.

use std::collections::HashMap;

use crate::model::Contact;
use crate::vault::Vault;
use crate::{Error, Result};

/// Output format for [`export_contacts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    Csv,
    Vcard,
}

impl ExportFormat {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "csv" => Ok(Self::Csv),
            "vcf" | "vcard" => Ok(Self::Vcard),
            other => Err(Error::Invalid(format!(
                "unknown export format {other:?} (use json, csv or vcf)"
            ))),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Vcard => "vcf",
        }
    }
}

/// Contacts that may be written by a bulk export of `main`.
///
/// * A member-role `main` vault is refused outright.
/// * Linked vaults whose role is [`SyncRole::Member`] are skipped.
pub fn exportable_contacts(main: &Vault, linked: &HashMap<String, Vault>) -> Result<Vec<Contact>> {
    main.require_owner_extract("export")?;
    let mut out: Vec<Contact> = main.contacts().cloned().collect();
    for v in linked.values() {
        if v.sync_role()?.is_member() {
            continue;
        }
        out.extend(v.contacts().cloned());
    }
    Ok(out)
}

/// Serialise `contacts` in `format`. Login passwords are included: this is a
/// bulk extraction, which is why member vaults cannot call it.
pub fn render_contacts(contacts: &[Contact], format: ExportFormat) -> Result<String> {
    match format {
        ExportFormat::Json => Ok(serde_json::to_string_pretty(contacts)?),
        ExportFormat::Csv => render_csv(contacts),
        ExportFormat::Vcard => Ok(render_vcard(contacts)),
    }
}

/// Export `main` (plus eligible linked vaults) as a string.
pub fn export_contacts(
    main: &Vault,
    linked: &HashMap<String, Vault>,
    format: ExportFormat,
) -> Result<String> {
    let contacts = exportable_contacts(main, linked)?;
    render_contacts(&contacts, format)
}

fn render_csv(contacts: &[Contact]) -> Result<String> {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record([
        "id",
        "first_name",
        "last_name",
        "company",
        "phone",
        "email",
        "street",
        "city",
        "state",
        "zip",
        "country",
        "notes",
    ])
    .map_err(|e| Error::Invalid(e.to_string()))?;
    for c in contacts {
        let notes = [c.note1.as_str(), c.note2.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        w.write_record([
            c.id.as_str(),
            c.first_name.as_str(),
            c.last_name.as_str(),
            c.company.as_str(),
            c.phone.as_str(),
            c.email.as_str(),
            c.address.street.as_str(),
            c.address.city.as_str(),
            c.address.state.as_str(),
            c.address.zip.as_str(),
            c.address.country.as_str(),
            notes.as_str(),
        ])
        .map_err(|e| Error::Invalid(e.to_string()))?;
    }
    let bytes = w.into_inner().map_err(|e| Error::Invalid(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| Error::Invalid(e.to_string()))
}

fn vcard_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

fn render_vcard(contacts: &[Contact]) -> String {
    let mut out = String::new();
    for c in contacts {
        out.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        let fn_name = {
            let n = format!("{} {}", c.first_name, c.last_name);
            let n = n.trim();
            if n.is_empty() {
                c.company.clone()
            } else {
                n.to_string()
            }
        };
        out.push_str(&format!("FN:{}\r\n", vcard_escape(&fn_name)));
        out.push_str(&format!(
            "N:{};{};;;\r\n",
            vcard_escape(&c.last_name),
            vcard_escape(&c.first_name)
        ));
        if !c.company.is_empty() {
            out.push_str(&format!("ORG:{}\r\n", vcard_escape(&c.company)));
        }
        if !c.phone.is_empty() {
            out.push_str(&format!("TEL:{}\r\n", vcard_escape(&c.phone)));
        }
        for p in &c.phones {
            if !p.value.is_empty() {
                out.push_str(&format!("TEL:{}\r\n", vcard_escape(&p.value)));
            }
        }
        if !c.email.is_empty() {
            out.push_str(&format!("EMAIL:{}\r\n", vcard_escape(&c.email)));
        }
        for e in &c.emails {
            if !e.value.is_empty() {
                out.push_str(&format!("EMAIL:{}\r\n", vcard_escape(&e.value)));
            }
        }
        if !c.note1.is_empty() || !c.note2.is_empty() {
            let notes = [c.note1.as_str(), c.note2.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            out.push_str(&format!("NOTE:{}\r\n", vcard_escape(&notes)));
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::KdfParams;
    use crate::model::Contact;
    use crate::vault::SyncRole;

    fn vault_with(name: &str, company: &str) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("{name}.vault"));
        let mut v = Vault::create_with_kdf(
            &path,
            name,
            "export-test-password",
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let mut c = Contact::new();
        c.company = company.into();
        c.first_name = "Pat".into();
        v.upsert_contact(c).unwrap();
        (dir, v)
    }

    #[test]
    fn member_vault_cannot_export() {
        let (_d, mut v) = vault_with("Member", "Secret Co");
        v.set_sync_role(SyncRole::Member).unwrap();
        let err = export_contacts(&v, &HashMap::new(), ExportFormat::Json)
            .unwrap_err()
            .to_string();
        assert!(err.contains("member vault"), "{err}");
        assert!(v.backup_to(v.path().with_extension("bak")).is_err());
    }

    #[test]
    fn personal_export_skips_linked_member_contacts() {
        let (_d1, personal) = vault_with("Personal", "Home Co");
        let (_d2, mut member) = vault_with("Company", "Shared Co");
        member.set_sync_role(SyncRole::Member).unwrap();
        let mut linked = HashMap::new();
        linked.insert(member.vault_id().to_string(), member);
        let json = export_contacts(&personal, &linked, ExportFormat::Json).unwrap();
        assert!(json.contains("Home Co"), "{json}");
        assert!(!json.contains("Shared Co"), "{json}");
        let csv = export_contacts(&personal, &linked, ExportFormat::Csv).unwrap();
        assert!(csv.contains("Home Co"));
        assert!(!csv.contains("Shared Co"));
        let vcf = export_contacts(&personal, &linked, ExportFormat::Vcard).unwrap();
        assert!(vcf.contains("Home Co"));
        assert!(!vcf.contains("Shared Co"));
    }
}
