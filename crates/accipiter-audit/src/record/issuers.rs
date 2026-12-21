//! The fields of the `system` record of a change of the trusted issuers (AUD-3.6).

use accipiter_contracts::documents::audit_record::AuditKind;
use accipiter_ports::{AuditError, IssuerChange, IssuerChangeKind, Status};
use serde_json::{Map, Value, json};

use super::{insert, outcome};

/// The `system` record of a change of the trusted issuers: `asked.action = "issuers_changed"`
/// and `asked.changes`, each entry with its issuer, its change, the names of the changed fields,
/// and the scopes added and removed when `max_scopes` changed (AUD-3.6).
pub(super) fn issuers_changed(changes: &[IssuerChange]) -> Result<Map<String, Value>, AuditError> {
    let entries: Vec<Value> = changes
        .iter()
        .map(|change| {
            let mut entry = Map::new();
            entry.insert("issuer_id".to_owned(), json!(change.issuer_id));
            entry.insert("change".to_owned(), json!(change.change.name()));
            if change.change == IssuerChangeKind::Changed {
                entry.insert("fields".to_owned(), json!(change.fields));
            }
            if let Some(scopes) = &change.scopes {
                entry.insert("scopes_added".to_owned(), json!(scopes.added));
                entry.insert("scopes_removed".to_owned(), json!(scopes.removed));
            }
            Value::Object(entry)
        })
        .collect();
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    body.insert(
        "asked".to_owned(),
        json!({ "action": "issuers_changed", "changes": entries }),
    );
    body.insert("outcome".to_owned(), outcome(&Status::Ok, None));
    Ok(body)
}

#[cfg(test)]
mod tests {
    use accipiter_ports::ScopeChanges;

    use super::*;

    #[test]
    fn aud_3_6_test_case_4b_the_record_names_corp_changed_max_scopes_and_the_scope_added() {
        let changes = [
            IssuerChange {
                issuer_id: "corp".to_owned(),
                change: IssuerChangeKind::Changed,
                fields: vec!["max_scopes"],
                scopes: Some(ScopeChanges {
                    added: vec!["accipiter:operate".to_owned()],
                    removed: Vec::new(),
                }),
            },
            IssuerChange {
                issuer_id: "partners".to_owned(),
                change: IssuerChangeKind::Added,
                fields: Vec::new(),
                scopes: None,
            },
        ];
        let body = issuers_changed(&changes).unwrap();
        assert_eq!(
            Value::Object(body),
            json!({
                "kind": "system",
                "asked": {
                    "action": "issuers_changed",
                    "changes": [
                        {
                            "issuer_id": "corp",
                            "change": "changed",
                            "fields": ["max_scopes"],
                            "scopes_added": ["accipiter:operate"],
                            "scopes_removed": [],
                        },
                        { "issuer_id": "partners", "change": "added" },
                    ],
                },
                "outcome": { "status": "ok" },
            })
        );
    }
}
