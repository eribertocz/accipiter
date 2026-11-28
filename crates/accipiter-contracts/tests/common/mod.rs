//! Helpers shared by the contract tests.

#![cfg(test)]

use std::path::PathBuf;

use serde_json::Value;

/// The directory `spec/contracts/` of the repository.
pub fn contracts_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/contracts")
}

/// Reads a JSON file under `spec/contracts/`.
pub fn read_json(relative: &str) -> Value {
    let path = contracts_directory().join(relative);
    let text = std::fs::read_to_string(&path).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Calls `$check!(<file stem>, <type>)` once per contract owned by Accipiter.
#[macro_export]
macro_rules! for_each_contract {
    ($check:ident) => {
        $check!("request", accipiter_contracts::documents::request::Request);
        $check!(
            "result",
            accipiter_contracts::documents::result::QueryResult
        );
        $check!(
            "error",
            accipiter_contracts::documents::error::ErrorDocument
        );
        $check!("receipt", accipiter_contracts::documents::receipt::Receipt);
        $check!("session", accipiter_contracts::documents::session::Session);
        $check!("catalog", accipiter_contracts::documents::catalog::Catalog);
        $check!(
            "capabilities",
            accipiter_contracts::documents::capabilities::Capabilities
        );
        $check!(
            "audit_record",
            accipiter_contracts::documents::audit_record::AuditRecord
        );
        $check!(
            "audit_seal",
            accipiter_contracts::documents::audit_seal::AuditSeal
        );
        $check!("job", accipiter_contracts::documents::job::Job);
    };
}
