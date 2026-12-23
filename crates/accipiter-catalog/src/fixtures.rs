//! Invented descriptions for the tests, in the form Menura writes them.

use serde_json::{Value, json};

/// The bytes of a description of `datasets`, without metrics.
pub(crate) fn description(datasets: &Value) -> Vec<u8> {
    let document = json!({
        "contract": "menura.model_description",
        "contract_version": "1.5.0",
        "model_hash": format!("sha256:{}", "1".repeat(64)),
        "security_fingerprint": format!("sha256:{}", "2".repeat(64)),
        "datasets": datasets,
        "metrics": [],
        "capabilities": { "compiler_version": "1.6.2" },
    });
    document.to_string().into_bytes()
}
