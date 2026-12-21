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
//! - [`receipt_key_set`]: the JWKS document of every key that has signed (RCP-4.3, RCP-4.4).
//!
//! This crate does not yet verify a receipt: `receipt verify` arrives in 0.6.0, and until then
//! `accipiter` reports it as not yet available.
//!
//! The fingerprint of a result does not depend on the order of its rows (RCP-3.2):
//!
//! ```
//! use accipiter_receipt::fingerprint::{Column, FingerprintAccumulator, LogicalType, Value};
//!
//! let columns = [Column {
//!     name: "region".to_owned(),
//!     logical_type: LogicalType::Text,
//!     nullable: false,
//! }];
//! let rows = [Value::Text("north".to_owned()), Value::Text("south".to_owned())];
//! let mut forward = FingerprintAccumulator::new(&columns).unwrap();
//! let mut backward = FingerprintAccumulator::new(&columns).unwrap();
//! for row in &rows {
//!     forward.add_row(std::slice::from_ref(row)).unwrap();
//! }
//! for row in rows.iter().rev() {
//!     backward.add_row(std::slice::from_ref(row)).unwrap();
//! }
//! assert_eq!(forward.finish(), backward.finish());
//! assert!(forward.finish().as_str().starts_with("acc-fp1:"));
//! ```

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
mod signer;
mod time;
mod user_receipt;

pub use error::ReceiptError;
pub use issuer::ReceiptComponent;
pub use jws::{ALGORITHM, RECEIPT_TYPE};
pub use key::{KeyRejected, ReceiptKey};
pub use key_set::receipt_key_set;
pub use signer::ReceiptSigner;
pub use user_receipt::{
    ColumnMeaning, EngineVersion, PERMISSIONS_NOTICE, Publication, ReceiptInputs, ReceiptSession,
    StartRecord, TableRead, data_versions_hash, user_receipt,
};
