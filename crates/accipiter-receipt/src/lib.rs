//! Build and sign receipts; the result fingerprint. Verification arrives in 0.6.0.
//!
//! - [`fingerprint`]: the result fingerprint `acc-fp1` (RCP-3).
//! - [`user_receipt`]: the user-level receipt of a result (RCP-1, RCP-2), from
//!   [`ReceiptInputs`].
//! - [`ReceiptSigner`]: signs a receipt as a JWS with the one key it holds (RCP-1.5, RCP-4.1),
//!   after recording that key in the history of the durable place (RCP-4.3); without that
//!   record no receipt is signed and no result may be delivered (RCP-4.7).
//! - [`ReceiptComponent`]: the receipt component of the request path, over Arrow batches
//!   (REC-11.4, RCP-1.1).
//! - The session summary (RCP-6.8a): signed by [`ReceiptComponent`] with the receipt key, as a
//!   JWS of type [`SESSION_SUMMARY_TYPE`].
//! - [`receipt_key_set`]: the JWKS document of every key that has signed (RCP-4.3, RCP-4.4).
//!
//! This crate does not yet verify a receipt: `receipt verify` arrives in 0.6.0, and until then
//! `accipiter` reports it as not yet available.

#![forbid(unsafe_code)]

mod arrow_rows;
mod base64url;
mod error;
pub mod fingerprint;
mod issuer;
mod jws;
mod key;
mod key_set;
mod logical_type_document;
mod session_summary;
mod signer;
mod time;
mod user_receipt;

pub use error::ReceiptError;
pub use issuer::ReceiptComponent;
pub use jws::{ALGORITHM, RECEIPT_TYPE, SESSION_SUMMARY_TYPE};
pub use key::{KeyRejected, ReceiptKey};
pub use key_set::receipt_key_set;
pub use signer::ReceiptSigner;
pub use user_receipt::{
    ColumnMeaning, EngineVersion, PERMISSIONS_NOTICE, Publication, ReceiptInputs, ReceiptSession,
    StartRecord, TableRead, data_versions_hash, user_receipt,
};
