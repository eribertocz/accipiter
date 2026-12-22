//! `[[receipts.revoked]]`: the receipt keys an administrator revokes in the configuration, one
//! entry per key with its `kid` and the instant `from` (RCP-4.6a, RCP-4.6b).
//!
//! Two entries with the same `kid`, a `kid` that is not a base64url RFC 7638 thumbprint, or a
//! `from` that is not an RFC 3339 instant with an offset are `value not allowed`; an entry without
//! `kid` or `from` is `required`. An entry that revokes the key of `receipts.signing_key` stops the
//! start (`revokes the signing key`): that is checked once the key is read.

use std::collections::BTreeSet;

use accipiter_core::parse_instant;
use accipiter_receipt::{ReceiptKey, Revocation, is_thumbprint};
use accipiter_storage::secrets::SecretsDirectory;
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;
use super::settings::Configuration;

/// The dotted key of the list of revocations.
pub const REVOKED: &str = "receipts.revoked";

/// The entries of `[[receipts.revoked]]`, as tables.
fn entries(table: &Table) -> impl Iterator<Item = (usize, Option<&Table>)> {
    table_at(table, "receipts")
        .and_then(|receipts| receipts.get("revoked"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(Value::as_table)
        .enumerate()
}

/// Every missing key of an entry and every value outside its form (RCP-4.6b).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let mut kids = BTreeSet::new();
    for (index, entry) in entries(table) {
        let Some(entry) = entry else {
            continue;
        };
        let path = |key: &str| format!("{REVOKED}[{index}].{key}");
        match entry.get("kid").and_then(Value::as_str) {
            None => found.push((path("kid"), Problem::Required)),
            Some(kid) if !is_thumbprint(kid) || !kids.insert(kid) => {
                found.push((path("kid"), Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
        match entry.get("from").and_then(Value::as_str) {
            None => found.push((path("from"), Problem::Required)),
            Some(from) if parse_instant(from).is_none() => {
                found.push((path("from"), Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
    }
}

/// The revocations of a configuration whose form is valid (RCP-4.6a).
pub fn revocations(table: &Table) -> Vec<Revocation> {
    entries(table)
        .filter_map(|(_, entry)| {
            let entry = entry?;
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            Revocation::new(text("kid")?, parse_instant(text("from")?)?)
        })
        .collect()
}

/// `revokes the signing key` on `receipts.revoked` when an entry of `configuration` names the key
/// that `receipts.signing_key` names, read from the secrets directory (RCP-4.6b). A key that
/// cannot be read is not compared here: the start fails on it with its own code (OPS-4.1a).
pub fn revoked_signing_key(configuration: &Configuration) -> Vec<Found> {
    let startup = &configuration.startup;
    if startup.revocations.is_empty() {
        return Vec::new();
    }
    let key = configuration
        .secrets_directory
        .as_ref()
        .and_then(|directory| SecretsDirectory::open(directory).ok())
        .and_then(|secrets| secrets.signing_key(&startup.receipt_key).ok())
        .and_then(|key| ReceiptKey::from_pkcs8(key.pkcs8()).ok());
    key.map_or_else(Vec::new, |key| {
        signing_key_findings(&startup.revocations, key.kid())
    })
}

/// `revokes the signing key` on `receipts.revoked` when one of `revocations` names `kid`, the key
/// of `receipts.signing_key` (RCP-4.6b).
fn signing_key_findings(revocations: &[Revocation], kid: &str) -> Vec<Found> {
    if revocations.iter().any(|revocation| revocation.kid() == kid) {
        vec![(REVOKED.to_owned(), Problem::RevokesSigningKey)]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KID: &str = "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k";
    const OTHER: &str = "0rTZBDqhT6IkJuPAvTL7Ac0Nh7oQYXV0c1b8u0mDF2w";

    fn findings(text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        form_findings(&text.parse().unwrap(), &mut found);
        found
    }

    fn entry(kid: &str, from: &str) -> String {
        format!("[[receipts.revoked]]\nkid = \"{kid}\"\nfrom = \"{from}\"\n")
    }

    #[test]
    fn rcp_4_6b_well_formed_entries_are_read() {
        let text = entry(KID, "2026-12-24T09:00:00Z") + &entry(OTHER, "2026-12-24T05:00:00-04:00");
        assert_eq!(findings(&text), []);
        let read = revocations(&text.parse().unwrap());
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].kid(), KID);
        assert_eq!(read[1].kid(), OTHER);
    }

    #[test]
    fn rcp_4_6b_a_repeated_or_malformed_kid_or_from_is_not_allowed() {
        let text = entry(KID, "2026-12-24T09:00:00Z")
            + &entry(KID, "2026-12-25T09:00:00Z")
            + &entry("abc", "2026-12-24T09:00:00")
            + "[[receipts.revoked]]\n";
        let not_allowed = |key: &str| (key.to_owned(), Problem::ValueNotAllowed);
        let required = |key: &str| (key.to_owned(), Problem::Required);
        assert_eq!(
            findings(&text),
            [
                not_allowed("receipts.revoked[1].kid"),
                not_allowed("receipts.revoked[2].kid"),
                not_allowed("receipts.revoked[2].from"),
                required("receipts.revoked[3].kid"),
                required("receipts.revoked[3].from"),
            ]
        );
    }

    #[test]
    fn rcp_4_6b_an_entry_that_names_the_signing_key_is_reported() {
        let read = revocations(&entry(KID, "2026-12-24T09:00:00Z").parse().unwrap());
        assert_eq!(
            signing_key_findings(&read, KID),
            [(REVOKED.to_owned(), Problem::RevokesSigningKey)]
        );
        assert_eq!(signing_key_findings(&read, OTHER), []);
        assert_eq!(
            Problem::RevokesSigningKey.message(),
            "revokes the signing key"
        );
        assert_eq!(Problem::RevokesSigningKey.rule(), "RCP-4.6b");
    }
}
