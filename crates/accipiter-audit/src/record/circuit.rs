//! The `system` record of a circuit breaker that opens or closes (LIM-9.6).

use accipiter_contracts::documents::audit_record::AuditKind;
use accipiter_ports::{AuditError, Status};
use serde_json::{Map, Value, json};

use super::{insert, outcome};

/// The fields of the record of the circuit breaker of `source`, which `opened` or closed (LIM-9.6).
pub(super) fn changed(source: &str, opened: bool) -> Result<Map<String, Value>, AuditError> {
    let action = if opened {
        "source_circuit_opened"
    } else {
        "source_circuit_closed"
    };
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    body.insert(
        "asked".to_owned(),
        json!({ "action": action, "target": source }),
    );
    body.insert("outcome".to_owned(), outcome(&Status::Ok, None));
    Ok(body)
}
