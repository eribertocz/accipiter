//! The compact serialization of a JWS (RFC 7515, section 7.1) over a receipt (RCP-4.1) and over
//! a session summary (RCP-6.8a).

use accipiter_contracts::base64;
use accipiter_contracts::canonical::{canonical_json, to_canonical_json};
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::{SignedReceipt, SignedSessionSummary};
use serde_json::{Map, Value};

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
        base64::encode_url(header(key, typ)?.as_bytes()),
        base64::encode_url(payload.as_bytes())
    );
    let signature = base64::encode_url(&key.sign(signing_input.as_bytes()));
    Ok(format!("{signing_input}.{signature}"))
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::base64::encode_url as encode;

    #[test]
    fn rcp_4_1_the_vectors_of_rfc_4648_without_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(encode(bytes.as_bytes()), text);
        }
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
    }
}
