//! What the door receives of a started request: the Arrow batches of the result, then the signed
//! receipt or an explicit error (REC-11.4 to REC-11.6).

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{CancelledBy, ResultColumn};
use arrow::array::RecordBatch;

use super::jobs::Departure;
use super::outlet::{self, Completed, Inlet, Next};
use super::withdrawal::{DroppedRequest, Withdrawal};

/// One item of a result stream.
///
/// Its [`fmt::Debug`] shows the size of a batch, never its values (ENG-3.10).
#[derive(Clone)]
pub enum ResultItem {
    /// A batch of the result, with the columns of the plan.
    Batch(RecordBatch),
    /// The next bytes of an exported file, in place of batches (JOB-5.4).
    Bytes(Vec<u8>),
    /// The signed receipt: the last item of a complete result (REC-11.4). A result received
    /// without it is not valid.
    Receipt(SignedReceipt),
    /// The explicit error that ends an incomplete result, without a receipt (REC-11.5,
    /// REC-11.6, RCP-1.2).
    Error(ErrorDocument),
    /// The request became this job, or its key is that of this one: the last item, and the only
    /// one of its answer (REC-8.4, REC-10.3a).
    Moved(Box<Job>),
}

impl fmt::Debug for ResultItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Batch(batch) => write!(
                formatter,
                "Batch({} rows, {} columns)",
                batch.num_rows(),
                batch.num_columns()
            ),
            Self::Bytes(bytes) => write!(formatter, "Bytes({})", bytes.len()),
            Self::Receipt(receipt) => formatter.debug_tuple("Receipt").field(receipt).finish(),
            Self::Error(error) => formatter.debug_tuple("Error").field(error).finish(),
            Self::Moved(job) => formatter.debug_tuple("Moved").field(job).finish(),
        }
    }
}

/// The result of one request, as it passes. Dropping it cancels the execution in the data
/// store, unless other requests share it (REC-9.3), and the request is recorded as cancelled by the
/// client (REC-12.1, REC-12.2), or by `limit` when its [`DroppedRequest`] says so (LIM-7.3).
#[derive(Debug)]
pub struct ResultStream {
    request_id: RequestId,
    columns: ResultColumns,
    items: Inlet,
    withdrawal: Withdrawal,
    dropped: DroppedRequest,
    departure: Departure,
}

/// The columns of a result, which the retry of SES-7.5 replaces by those of its own plan before
/// any data leaves.
#[derive(Debug, Clone)]
pub(super) struct ResultColumns(Arc<RwLock<Vec<ResultColumn>>>);

impl ResultColumns {
    /// The columns `columns`.
    pub(super) fn new(columns: Vec<ResultColumn>) -> Self {
        Self(Arc::new(RwLock::new(columns)))
    }

    /// The columns now.
    fn get(&self) -> Vec<ResultColumn> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Replaces them by `columns`.
    pub(super) fn replace(&self, columns: Vec<ResultColumn>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = columns;
    }
}

impl ResultStream {
    pub(super) const fn new(
        request_id: RequestId,
        columns: ResultColumns,
        items: Inlet,
        withdrawal: Withdrawal,
        dropped: DroppedRequest,
        departure: Departure,
    ) -> Self {
        Self {
            request_id,
            columns,
            items,
            withdrawal,
            dropped,
            departure,
        }
    }

    /// The stream of the request `request_id`, whose answer is `job`.
    pub(super) async fn of_job(request_id: RequestId, job: Box<Job>) -> Self {
        let (delivery, items) = outlet::outlet();
        delivery.moved(job).await;
        Self::new(
            request_id,
            ResultColumns::new(Vec::new()),
            items,
            Withdrawal::default(),
            DroppedRequest::default(),
            Departure::default(),
        )
    }

    /// The identifier of the request (REC-3.2).
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    /// The columns of the result, in order, with the logical type of each as the plan writes
    /// it (REC-8.5): what a door needs to write the result in its format. A door reads them
    /// when it writes them: a request retried under SES-7.5 before any data left has the
    /// columns of the plan of its retry.
    #[must_use]
    pub fn columns(&self) -> Vec<ResultColumn> {
        self.columns.get()
    }

    /// The next item, or `None` after the receipt or the error, once the client took every item
    /// before it.
    pub async fn next(&mut self) -> Option<ResultItem> {
        self.all_taken();
        self.next_ahead().await
    }

    /// The next item, or `None` after the receipt or the error, asked while the client still
    /// takes the ones before it. The receipt comes only once the door tells that the client took
    /// every batch ([`ResultStream::all_taken`]).
    pub async fn next_ahead(&mut self) -> Option<ResultItem> {
        self.items.next().await
    }

    /// Tells that the client took every batch received so far.
    pub fn all_taken(&self) {
        self.items.all_taken();
    }

    /// Tells that the door is about to send the first byte of the result, and answers whether it
    /// may: a request that becomes a job sends none, and its next item says so (API-3.5, JOB-4.3a).
    #[must_use]
    pub fn leave(&self) -> bool {
        self.departure.leave()
    }

    /// As [`ResultStream::next_ahead`], or that every batch was received (JOB-1.4a).
    pub(super) async fn next_or_all_given(&mut self) -> Next {
        self.items.next_or_all_given().await
    }

    /// What the result is, once its receipt was received.
    pub(super) fn completed(&self) -> Option<Completed> {
        self.items.completed()
    }

    /// What ends the request before its result does.
    pub(super) fn stopper(&self) -> Withdrawal {
        self.withdrawal.clone()
    }

    /// Waits until the result ended with an error, whatever still waits to be received, and gives
    /// it: for a door whose client takes nothing.
    pub async fn failed(&self) -> ErrorDocument {
        self.items.failed().await
    }

    /// Cancels the request because its client takes no data: it ends with `ACC_LIM_SLOW_CLIENT`,
    /// cancelled by `limit` (LIM-7.3).
    pub fn cancel_slow_client(&self) {
        self.withdrawal.withdraw(CancelledBy::Limit);
    }
}

impl Drop for ResultStream {
    fn drop(&mut self) {
        self.withdrawal.withdraw(self.dropped.by());
    }
}
