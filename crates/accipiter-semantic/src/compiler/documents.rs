//! The documents handed to Menura: the query, with the question unchanged and the pinned time
//! zone and reference time (REC-6.1), and the security context of the identity (REC-6.2).

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{CompileFailure, CompileRequest, Identity, SecurityContext};
use serde_json::{Map, Value, json};

/// The version of `menura.query` written: the one that admits every member of the question that
/// Menura 1.8.0 reads, `grouping_sets` included (Menura QRY-4.7).
const QUERY_CONTRACT_VERSION: &str = "1.5.0";

/// The version of `menura.security_context` written.
const SECURITY_CONTEXT_CONTRACT_VERSION: &str = "1.1.0";

/// The `menura.query` document of `request` (REC-6.1).
pub(super) fn query(request: &CompileRequest<'_>) -> Result<Vec<u8>, CompileFailure> {
    let mut document = Map::new();
    document.insert("contract".to_owned(), json!("menura.query"));
    document.insert("contract_version".to_owned(), json!(QUERY_CONTRACT_VERSION));
    document.insert("time_zone".to_owned(), json!(request.time_zone));
    document.insert("reference_time".to_owned(), json!(request.reference_time));
    match request.question {
        RequestForm::Query(query) => {
            document.insert("query".to_owned(), Value::Object(query.clone()))
        }
        RequestForm::Sql(sql) => document.insert("sql".to_owned(), json!(sql.as_str())),
    };
    serde_json::to_vec(&document).map_err(|_| CompileFailure::Internal)
}

/// The `menura.security_context` document of `identity`: the members of its
/// [`SecurityContext`], its Menura subject, its roles and its attributes (IDN-7, REC-6.2). The
/// audit log seals the same [`SecurityContext`] (AUD-3.2).
pub(crate) fn security_context(identity: &Identity) -> Result<Vec<u8>, CompileFailure> {
    let mut document = SecurityContext::of(identity).members();
    document.insert("contract".to_owned(), json!("menura.security_context"));
    document.insert(
        "contract_version".to_owned(),
        json!(SECURITY_CONTEXT_CONTRACT_VERSION),
    );
    serde_json::to_vec(&Value::Object(document)).map_err(|_| CompileFailure::Internal)
}
