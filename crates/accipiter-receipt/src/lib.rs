//! Build, sign and verify receipts; the result fingerprint.
//!
//! - [`fingerprint`]: the result fingerprint `acc-fp2` (RCP-3).
//! - [`user_receipt`]: the user-level receipt of a result (RCP-1, RCP-2), from
//!   [`ReceiptInputs`].
//! - [`ReceiptSigner`]: signs a receipt as a JWS with the one key it holds (RCP-1.5, RCP-4.1),
//!   after recording that key in the history of the durable place (RCP-4.3); without that
//!   record no receipt is signed and no result may be delivered (RCP-4.7).
//! - [`ReceiptComponent`]: the receipt component of the request path, over Arrow batches
//!   (REC-11.4, RCP-1.1).
//! - [`batch_fingerprinter`]: the fingerprint of a result over its Arrow batches, as that component
//!   computes it (RCP-3.3b).
//! - [`receipt_key_set`]: the JWKS document of every recorded key, with the revocations
//!   of [`record_revocations`] (RCP-4.3, RCP-4.4, RCP-4.6a).
//! - [`verify_receipt`]: a receipt checked against the published keys ([`PublishedKeys`]), as
//!   Verify and `accipiter receipt verify` do (RCP-6.2a, RCP-6.3a), and
//!   [`SavedResult`]: a result saved as it was delivered, with its fingerprint and the receipt
//!   inside an exported file (RCP-7.4).
//! - The session summary (RCP-6.8a): signed by [`ReceiptComponent`] with the receipt key, as a
//!   JWS of type [`SESSION_SUMMARY_TYPE`].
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
//! assert!(forward.finish().as_str().starts_with("acc-fp2:"));
//! ```

#![forbid(unsafe_code)]

mod arrow_rows;
mod error;
pub mod fingerprint;
mod issuer;
mod jws;
mod key;
mod key_set;
mod logical_type_document;
mod published;
mod revocation;
mod saved_result;
mod session_summary;
mod signer;
mod time;
mod user_receipt;
mod verification;

pub use error::ReceiptError;
pub use issuer::{ReceiptComponent, batch_fingerprinter};
pub use jws::{ALGORITHM, RECEIPT_TYPE, SESSION_SUMMARY_TYPE};
pub use key::{KeyRejected, ReceiptKey};
pub use key_set::{receipt_key_form, receipt_key_set};
pub use published::PublishedKeys;
pub use revocation::{Revocation, is_thumbprint, record_revocations};
pub use saved_result::{FingerprintCheck, ResultUnreadable, SavedResult};
pub use signer::ReceiptSigner;
pub use user_receipt::{
    ColumnMeaning, EngineVersion, PERMISSIONS_NOTICE, Publication, ReceiptInputs, ReceiptSession,
    StartRecord, TableRead, data_versions_hash, user_receipt,
};
pub use verification::{CompactReceipt, VerifiedReceipt, verify_receipt};
