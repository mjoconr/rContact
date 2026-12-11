//! Keeps login passwords out of the web view.
//!
//! Contacts sent to the UI carry [`PASSWORD_MASK`] instead of each stored login
//! password (and each previous password in the history). The real value only
//! leaves Rust through the gated "Show" / "Copy" commands, after the user has
//! confirmed with Face ID / Touch ID / the app PIN or the master password.
//!
//! When the UI saves a contact, every password that still holds the mask is
//! put back from the stored contact ([`restore_masked`], called by
//! [`crate::Vault::upsert_contact`]), so editing a contact without revealing its
//! passwords never overwrites them.

use zeroize::Zeroize;

use crate::model::Contact;
use crate::{Error, Result};

/// Stand-in for a stored login password in contacts sent to the UI. Uses
/// invisible separators so it can't collide with a password anyone would type.
pub const PASSWORD_MASK: &str = "\u{2063}rcontact:hidden-password\u{2063}";

/// `true` when `s` is the stand-in rather than a real password.
pub fn is_masked(s: &str) -> bool {
    s == PASSWORD_MASK
}

fn mask(s: &mut String) {
    if !s.is_empty() && !is_masked(s) {
        s.zeroize();
        s.push_str(PASSWORD_MASK);
    }
}

/// Replace every login password and previous password in `c` with the mask.
/// Empty passwords stay empty, so the UI still knows a login has none.
pub fn redact_contact(c: &mut Contact) {
    for cr in &mut c.credentials {
        mask(&mut cr.password);
        for h in &mut cr.password_history {
            mask(&mut h.password);
        }
    }
}

/// `c` with its login passwords masked (see [`redact_contact`]).
pub fn redacted(mut c: Contact) -> Contact {
    redact_contact(&mut c);
    c
}

/// Put the stored passwords back wherever `incoming` still holds the mask.
///
/// * A masked password is restored from the stored login with the same id.
///   If there is no such login, the save is refused rather than storing the
///   mask (or an empty password) by mistake.
/// * The password history is managed in Rust: if any entry is masked, the
///   stored history of that login is used as it is.
pub fn restore_masked(incoming: &mut Contact, stored: Option<&Contact>) -> Result<()> {
    for cr in &mut incoming.credentials {
        let old = stored.and_then(|s| {
            s.credentials
                .iter()
                .find(|o| !cr.id.is_empty() && o.id == cr.id)
        });
        if is_masked(&cr.password) {
            let Some(old) = old else {
                return Err(Error::Invalid(
                    "A hidden login password could not be matched to the saved login. Please reopen the contact and try again.".into(),
                ));
            };
            cr.password.zeroize();
            cr.password.push_str(&old.password);
        }
        if cr.password_history.iter().any(|h| is_masked(&h.password)) {
            match old {
                Some(old) => cr.password_history = old.password_history.clone(),
                None => cr.password_history.retain(|h| !is_masked(&h.password)),
            }
        }
    }
    Ok(())
}

/// The stored password of login `login_id` on `c`, or one of its previous
/// passwords (`history_index` into `password_history`, oldest first).
pub fn login_password<'a>(
    c: &'a Contact,
    login_id: &str,
    history_index: Option<usize>,
) -> Option<&'a str> {
    let cr = c.credentials.iter().find(|cr| cr.id == login_id)?;
    match history_index {
        None => Some(cr.password.as_str()),
        Some(i) => cr.password_history.get(i).map(|h| h.password.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CredentialEntry, PasswordHistoryEntry};

    fn contact() -> Contact {
        let mut c = Contact::new();
        c.first_name = "Sample".into();
        let mut a = CredentialEntry::new("Bank", "https://bank.example", "user1", "Secret-One-1");
        a.password_history.push(PasswordHistoryEntry {
            password: "Old-Secret-0".into(),
            changed_at: 1,
        });
        c.credentials.push(a);
        c.credentials
            .push(CredentialEntry::new("No password", "", "user2", ""));
        c
    }

    #[test]
    fn redaction_hides_passwords_and_history_but_keeps_empty_ones_empty() {
        let c = contact();
        let r = redacted(c.clone());
        assert_eq!(r.credentials[0].password, PASSWORD_MASK);
        assert_eq!(r.credentials[0].password_history[0].password, PASSWORD_MASK);
        assert_eq!(r.credentials[0].password_history[0].changed_at, 1);
        assert_eq!(r.credentials[1].password, "");
        // Everything else is untouched.
        assert_eq!(r.credentials[0].username, "user1");
        assert_eq!(r.first_name, "Sample");
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("Secret-One-1"), "{json}");
        assert!(!json.contains("Old-Secret-0"), "{json}");
        // Redacting twice is harmless.
        assert_eq!(redacted(r.clone()), r);
    }

    #[test]
    fn restoring_puts_back_unrevealed_passwords_only() {
        let stored = contact();
        let mut incoming = redacted(stored.clone());
        incoming.credentials[0].username = "changed-user".into();
        restore_masked(&mut incoming, Some(&stored)).unwrap();
        assert_eq!(incoming.credentials[0].password, "Secret-One-1");
        assert_eq!(
            incoming.credentials[0].password_history,
            stored.credentials[0].password_history
        );
        assert_eq!(incoming.credentials[0].username, "changed-user");
        assert_eq!(incoming.credentials[1].password, "");

        // A newly typed password wins over the stored one.
        let mut typed = redacted(stored.clone());
        typed.credentials[0].password = "Brand-New-2".into();
        restore_masked(&mut typed, Some(&stored)).unwrap();
        assert_eq!(typed.credentials[0].password, "Brand-New-2");
    }

    #[test]
    fn a_mask_without_a_stored_login_is_refused() {
        let stored = contact();
        let mut incoming = redacted(stored.clone());
        incoming.credentials[0].id = "someone-else".into();
        assert!(restore_masked(&mut incoming, Some(&stored)).is_err());
        let mut fresh = redacted(stored);
        assert!(restore_masked(&mut fresh, None).is_err());
    }

    #[test]
    fn masked_history_on_an_unknown_login_is_dropped() {
        let mut incoming = contact();
        incoming.credentials[0].password_history[0].password = PASSWORD_MASK.into();
        restore_masked(&mut incoming, None).unwrap();
        assert!(incoming.credentials[0].password_history.is_empty());
    }

    #[test]
    fn looks_up_current_and_previous_passwords() {
        let c = contact();
        let id = c.credentials[0].id.clone();
        assert_eq!(login_password(&c, &id, None), Some("Secret-One-1"));
        assert_eq!(login_password(&c, &id, Some(0)), Some("Old-Secret-0"));
        assert_eq!(login_password(&c, &id, Some(1)), None);
        assert_eq!(login_password(&c, "missing", None), None);
    }
}
