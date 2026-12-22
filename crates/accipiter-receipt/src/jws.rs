//! The compact serialization of a JWS (RFC 7515, section 7.1) over a receipt (RCP-4.1) and over
//! a session summary (RCP-6.8a).

use accipiter_contracts::canonical::{canonical_json, to_canonical_json};
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::{SignedReceipt, SignedSessionSummary};
use serde_json::{Map, Value};

use crate::base64url;
use crate::error::ReceiptError;
use crate::key::ReceiptKey;

/// The `typ` of a receipt JWS (RCP-4.1).
pub const RECEIPT_TYPE: &str = "accipiter-receipt+jws";

/// The `typ` of a session summary JWS (RCP-6.8a).
pub const SESSION_SUMMARY_TYPE: &str = "accipiter-session-summary+jws";

/// The `alg` of a receipt JWS: Ed25519 (RFC 8037).
pub const ALGORITHM: &str = "EdDSA";

/// The protected header of a JWS of type `typ` signed by `key`, in canonical JSON.
fn header(key: &ReceiptKey, typ: &str) -> Result<String, ReceiptError> {
    let mut members = Map::new();
    members.insert("alg".to_owned(), Value::from(ALGORITHM));
    members.insert("kid".to_owned(), Value::from(key.kid()));
    members.insert("typ".to_owned(), Value::from(typ));
    canonical_json(&Value::Object(members)).map_err(|_| ReceiptError::Internal)
}

/// `receipt` signed by `key`: the header, the RFC 8785 form of the receipt as the payload, and
/// the Ed25519 signature of both (RCP-4.1).
pub(crate) fn sign(receipt: &Receipt, key: &ReceiptKey) -> Result<SignedReceipt, ReceiptError> {
    let payload = to_canonical_json(receipt).map_err(|_| ReceiptError::Internal)?;
    SignedReceipt::try_from(compact(RECEIPT_TYPE, &payload, key)?)
        .map_err(|_| ReceiptError::Internal)
}

/// The summary `payload` signed by `key`, written as a receipt is (RCP-6.8a).
pub(crate) fn sign_summary(
    payload: &Value,
    key: &ReceiptKey,
) -> Result<SignedSessionSummary, ReceiptError> {
    let payload = canonical_json(payload).map_err(|_| ReceiptError::Internal)?;
    SignedSessionSummary::try_from(compact(SESSION_SUMMARY_TYPE, &payload, key)?)
        .map_err(|_| ReceiptError::Internal)
}

/// The compact JWS of type `typ` over the canonical `payload`, signed by `key`.
fn compact(typ: &str, payload: &str, key: &ReceiptKey) -> Result<String, ReceiptError> {
    let signing_input = format!(
        "{}.{}",
        base64url::encode(header(key, typ)?.as_bytes()),
        base64url::encode(payload.as_bytes())
    );
    let signature = base64url::encode(&key.sign(signing_input.as_bytes()));
    Ok(format!("{signing_input}.{signature}"))
}

/// The decoded payload of the compact JWS `compact`, as a JSON object; `None` when it is not
/// three parts or its payload is not a base64url JSON object.
pub(crate) fn payload(compact: &str) -> Option<Map<String, Value>> {
    let mut parts = compact.split('.');
    let (Some(_), Some(payload), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    serde_json::from_slice(&base64url::decode(payload)?).ok()
}
