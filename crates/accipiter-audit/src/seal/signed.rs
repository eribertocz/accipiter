//! The signature of the documents the seal signing key signs, seals and summaries (AUD-7.1a,
//! AUD-7.2, AUD-9.3a): `kid` names the key, and `signature` is the Ed25519 signature, in standard
//! base64, over the RFC 8785 canonical form of the document without `signature`.

use serde_json::{Map, Value, json};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::AuditError;

use super::key::SealKey;
use super::public_key::SealKeySet;

/// The canonical bytes of `document` with the `kid` of `key` and its signature.
///
/// # Errors
///
/// [`AuditError::Internal`] when the document cannot be written as canonical JSON.
pub(crate) fn signed(
    mut document: Map<String, Value>,
    key: &SealKey,
) -> Result<Vec<u8>, AuditError> {
    document.insert("kid".to_owned(), json!(key.kid()));
    let unsigned = Value::Object(document.clone());
    let unsigned = canonical_json(&unsigned).map_err(|_| AuditError::Internal)?;
    let signature = base64::encode(&key.sign(unsigned.as_bytes()), Encoding::StandardPadded);
    document.insert("signature".to_owned(), json!(signature));
    canonical_json(&Value::Object(document))
        .map(String::into_bytes)
        .map_err(|_| AuditError::Internal)
}

/// Whether the signature of `document` verifies with the key of `keys` that its `kid` names.
pub(crate) fn is_signed(mut document: Map<String, Value>, keys: &SealKeySet) -> bool {
    let signature = document.remove("signature").and_then(|signature| {
        signature
            .as_str()
            .and_then(|text| base64::decode(text, Encoding::StandardPadded))
    });
    let kid = document
        .get("kid")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let unsigned = canonical_json(&Value::Object(document)).ok();
    match (signature, kid, unsigned) {
        (Some(signature), Some(kid), Some(unsigned)) => {
            keys.verifies(&kid, unsigned.as_bytes(), &signature)
        }
        _ => false,
    }
}
