//! The compact serialization of a JWS (RFC 7515, section 7.1) over a receipt (RCP-4.1).

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::canonical::{canonical_json, to_canonical_json};
use accipiter_contracts::documents::receipt::Receipt;
use serde_json::{Map, Value};

use crate::base64url;
use crate::error::ReceiptError;
use crate::key::ReceiptKey;

/// The `typ` of a receipt JWS (RCP-4.1).
pub const RECEIPT_TYPE: &str = "accipiter-receipt+jws";

/// The `alg` of a receipt JWS: Ed25519 (RFC 8037).
pub const ALGORITHM: &str = "EdDSA";

/// The protected header of a receipt signed by `key`, in canonical JSON.
fn header(key: &ReceiptKey) -> Result<String, ReceiptError> {
    let mut members = Map::new();
    members.insert("alg".to_owned(), Value::from(ALGORITHM));
    members.insert("kid".to_owned(), Value::from(key.kid()));
    members.insert("typ".to_owned(), Value::from(RECEIPT_TYPE));
    canonical_json(&Value::Object(members)).map_err(|_| ReceiptError::Internal)
}

/// `receipt` signed by `key`: the header, the RFC 8785 form of the receipt as the payload, and
/// the Ed25519 signature of both (RCP-4.1).
pub(crate) fn sign(receipt: &Receipt, key: &ReceiptKey) -> Result<SignedReceipt, ReceiptError> {
    let payload = to_canonical_json(receipt).map_err(|_| ReceiptError::Internal)?;
    let signing_input = format!(
        "{}.{}",
        base64url::encode(header(key)?.as_bytes()),
        base64url::encode(payload.as_bytes())
    );
    let signature = base64url::encode(&key.sign(signing_input.as_bytes()));
    SignedReceipt::try_from(format!("{signing_input}.{signature}"))
        .map_err(|_| ReceiptError::Internal)
}
