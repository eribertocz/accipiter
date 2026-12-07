//! The interface of the receipt component: the result fingerprint while the batches pass,
//! the signed receipt at the end (REC-11.4, RCP-1), and the document of the public keys
//! (RCP-4.3). Only the component holds the key (RCP-1.5).

use std::collections::BTreeSet;
use std::fmt;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::{RequestId, SignedReceipt};
use arrow::array::RecordBatch;

use crate::{
    ColumnMeaning, ManifestId, ModelVersion, PortFuture, RecordPosition, ResultColumn, StoreError,
    UtcTimestamp,
};

/// Why the fingerprint could not take a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintFailure {
    /// The batch does not have the columns of the plan, in name, order or type (REC-8.5).
    ResultSchemaMismatch,
    /// An unexpected failure (ERR-1.9).
    Internal,
}

/// The fingerprint of one result, computed while its batches pass (REC-11.4).
pub trait ResultFingerprinter: Send + Sync {
    /// Adds the rows of `batch`.
    ///
    /// # Errors
    ///
    /// [`FingerprintFailure`].
    fn add(&mut self, batch: &RecordBatch) -> Result<(), FingerprintFailure>;

    /// The fingerprint of the rows added so far.
    fn finish(&self) -> String;
}

/// Why no receipt was signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptFailure {
    /// `ACC_RCP_SIGNING_UNAVAILABLE`: the key cannot sign now (RCP-4.7).
    SigningUnavailable,
    /// `ACC_INTERNAL` (ERR-1.9).
    Internal,
}

impl ReceiptFailure {
    /// The code of the failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::SigningUnavailable => ErrorCode::RcpSigningUnavailable,
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for ReceiptFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for ReceiptFailure {}

/// Why the document of the receipt keys could not be built (RCP-4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySetFailure {
    /// The durable place, which keeps the history of the keys, failed.
    Storage(StoreError),
    /// `ACC_INTERNAL` (ERR-1.9).
    Internal,
}

impl KeySetFailure {
    /// The code of the failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Storage(error) => error.code(),
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for KeySetFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for KeySetFailure {}

/// What the user-level receipt of a result states (RCP-2.1). Nothing here is a value of the
/// result, an identity or a field of the plan other than the column meanings (RCP-1.3, RCP-1.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptFacts {
    /// The request, which identifies the receipt (RCP-1.6).
    pub request_id: RequestId,
    /// When the executor delivered the last batch (RCP-2.2).
    pub computed_at: UtcTimestamp,
    /// When the result is delivered (RCP-2.2).
    pub delivered_at: UtcTimestamp,
    /// The pinned model (REC-5.4).
    pub model: ModelVersion,
    /// The pinned publication (REC-5.4).
    pub manifest_id: ManifestId,
    /// The logical names of the tables read (RCP-2.10).
    pub tables_read: BTreeSet<String>,
    /// The pinned reference time.
    pub reference_time: String,
    /// The pinned time zone.
    pub time_zone: String,
    /// The meaning of each column (RCP-2.6).
    pub columns: Vec<ColumnMeaning>,
    /// The rows of the result.
    pub rows: u64,
    /// The fingerprint of the result.
    pub fingerprint: String,
    /// The dialect of the engine that computed it.
    pub dialect: String,
    /// The version of that engine.
    pub engine_version: String,
    /// The start record of the request in the audit log (RCP-2.9).
    pub start_record: RecordPosition,
}

/// Fingerprints results, signs their receipts and publishes the public keys that verify them.
pub trait ReceiptIssuer: Send + Sync {
    /// A fingerprint of a result with the columns `columns` (RCP-3).
    ///
    /// # Errors
    ///
    /// [`FingerprintFailure`] when the columns cannot be fingerprinted.
    fn fingerprinter(
        &self,
        columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure>;

    /// The signed user-level receipt of `facts` (RCP-1.1, RCP-4.1).
    ///
    /// # Errors
    ///
    /// [`ReceiptFailure`]: the result must then not be delivered (RCP-4.7).
    fn issue<'a>(
        &'a self,
        facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>>;

    /// The JWKS document of the receipt keys, current and previous, as it is published at
    /// `/.well-known/accipiter-receipt-keys` (RCP-4.3, RCP-4.4).
    ///
    /// # Errors
    ///
    /// [`KeySetFailure`] when the document cannot be built.
    fn key_set(&self) -> PortFuture<'_, Result<String, KeySetFailure>>;
}
