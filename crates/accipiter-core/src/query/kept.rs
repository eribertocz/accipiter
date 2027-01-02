//! The receipts of the results, in every format: kept in the durable store before the result is
//! delivered whole, and read back by the identity that made the request only (RCP-5.1, API-4.1,
//! API-4.2, ERR-1.7).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{Identity, ReceiptOwner};

use super::{QueryPath, failures};

impl QueryPath {
    /// Keeps `receipt`, the receipt of the request `request_id` of `identity`, so that
    /// [`QueryPath::kept_receipt`] gives it (RCP-5.1, API-4.1, API-4.2).
    ///
    /// # Errors
    ///
    /// The error document of the store that did not keep it, with `request_id`.
    pub async fn keep_receipt(
        &self,
        request_id: RequestId,
        identity: &Identity,
        receipt: &SignedReceipt,
    ) -> Result<(), Box<ErrorDocument>> {
        self.components
            .kept_receipts
            .keep(request_id, &ReceiptOwner::of(identity), receipt)
            .await
            .map_err(|error| Box::new(failures::code(error.code(), request_id)))
    }

    /// Keeps `receipt` as [`Self::keep_receipt`], for the job `job_id`, which may run more than
    /// once: the receipt of its last run is the one kept (JOB-1.2a, JOB-2.3).
    pub(super) async fn keep_job_receipt(
        &self,
        job_id: RequestId,
        identity: &Identity,
        receipt: &SignedReceipt,
    ) -> Result<(), Box<ErrorDocument>> {
        self.components
            .kept_receipts
            .keep_again(job_id, &ReceiptOwner::of(identity), receipt)
            .await
            .map_err(|error| Box::new(failures::code(error.code(), job_id)))
    }

    /// The receipt kept under `requested`, a `request_id` as the client wrote it, when
    /// `identity` made that request; answering `reading`, the request that asks for it.
    ///
    /// # Errors
    ///
    /// `ACC_RCP_NOT_FOUND`, with the same document, for an identifier that is not a
    /// `request_id`, an unknown one and one of another identity (ERR-1.7); the error of the
    /// store when it cannot be read.
    pub async fn kept_receipt(
        &self,
        reading: RequestId,
        identity: &Identity,
        requested: &str,
    ) -> Result<SignedReceipt, Box<ErrorDocument>> {
        let not_found = || Box::new(failures::code(ErrorCode::RcpNotFound, reading));
        let Ok(request_id) = RequestId::parse(requested) else {
            return Err(not_found());
        };
        match self
            .components
            .kept_receipts
            .find(request_id, &ReceiptOwner::of(identity))
            .await
        {
            Ok(Some(receipt)) => Ok(receipt),
            Ok(None) => Err(not_found()),
            Err(error) => Err(Box::new(failures::code(error.code(), reading))),
        }
    }
}
