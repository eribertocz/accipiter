//! The form of every object the sessions write in the durable place, checked from its key and its
//! bytes alone (ADM-10.9): the entries of the adopted publications and the history of the ticket
//! keys.

use accipiter_ports::{ManifestId, ObjectForm, ObjectKey};

use crate::adoptions::{self, ADOPTIONS_FOLDER, SUFFIX};
use crate::tickets::{HISTORY_FOLDER, is_key_record};

/// The form of the object of the durable place at `key` with the content `bytes`.
#[must_use]
pub fn session_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let valid = match key.as_str().split_once('/') {
        Some((ADOPTIONS_FOLDER, name)) => is_entry(name, bytes),
        Some((HISTORY_FOLDER, _)) => is_key_record(key, bytes),
        _ => return ObjectForm::Undefined,
    };
    ObjectForm::of(valid)
}

/// Whether `bytes` are the entry its key names, `<environment>/<manifest_id>.json` (SES-6.6).
fn is_entry(name: &str, bytes: &[u8]) -> bool {
    let named = name.split_once('/').and_then(|(environment, rest)| {
        let manifest_id = ManifestId::new(rest.strip_suffix(SUFFIX)?)?;
        adoptions::decode(environment, &manifest_id, bytes)
    });
    named.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_10_9_an_adoption_has_its_form_and_a_changed_one_has_not() {
        let id = "4bf92f3577b34da6a3ce929d0e0e4736";
        let content = format!(
            r#"{{"adopted_at":"2026-11-29T12:00:01.000005Z","environment":"prod","manifest_id":"{id}","published_at":"2026-11-29T11:00:00Z"}}"#
        );
        let form = |name: &str, bytes: &[u8]| session_form(&ObjectKey::new(name).unwrap(), bytes);
        let name = format!("adoptions/prod/{id}.json");
        assert_eq!(form(&name, content.as_bytes()), ObjectForm::Valid);
        assert_eq!(form(&name, b"{}"), ObjectForm::Invalid);
        let moved = format!("adoptions/test/{id}.json");
        assert_eq!(form(&moved, content.as_bytes()), ObjectForm::Invalid);
        assert_eq!(form("adoptions/prod", b"{}"), ObjectForm::Invalid);
        assert_eq!(form("receipts/other", b"{}"), ObjectForm::Undefined);
    }
}
