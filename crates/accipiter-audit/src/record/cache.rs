//! What the records say of the cache: the range and the mark of a purge (CCH-7.2), and the
//! withdrawal of a publication (CCH-6.4).

use accipiter_contracts::documents::audit_record::AuditKind;
use accipiter_ports::{AdminAction, AuditError, PurgeRange, Withdrawal};
use serde_json::{Map, Value, json};

use super::insert;

/// Adds to `asked` what a purge covers.
pub(super) fn add_range(asked: &mut Map<String, Value>, range: &PurgeRange) {
    asked.insert("range".to_owned(), json!(range.name()));
    match range {
        PurgeRange::All => {}
        PurgeRange::Table(table) => {
            asked.insert("table".to_owned(), json!(table));
        }
        PurgeRange::Publication(manifest_id) => {
            asked.insert("manifest_id".to_owned(), json!(manifest_id.as_str()));
        }
    }
}

/// Adds to `outcome` the number of the mark of `action`, if it is a purge that was made.
pub(super) fn add_mark(outcome: &mut Value, action: &AdminAction) {
    let mark = action.purge.as_ref().and_then(|purge| purge.mark);
    if let (Some(mark), Value::Object(members)) = (mark, outcome) {
        members.insert("mark".to_owned(), json!(mark));
    }
}

/// The fields of the `system` record of `withdrawal`: the publication, and the entries it removed
/// from the memory of the replica.
pub(super) fn withdrawn(withdrawal: &Withdrawal) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    let asked = json!({
        "action": "cache_publication_withdrawn",
        "manifest_id": withdrawal.manifest_id.as_str(),
    });
    body.insert("asked".to_owned(), asked);
    let outcome = json!({ "status": "ok", "entries_removed": withdrawal.removed });
    body.insert("outcome".to_owned(), outcome);
    Ok(body)
}
