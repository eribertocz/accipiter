//! What the door receives of a started request: the Arrow batches of the result, then the signed
//! receipt or an explicit error (REC-11.4 to REC-11.6).

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::ResultColumn;
use arrow::array::RecordBatch;
use tokio::sync::mpsc;

use super::withdrawal::Withdrawal;

/// One item of a result stream.
///
/// Its [`fmt::Debug`] shows the size of a batch, never its values (ENG-3.10).
#[derive(Clone)]
pub enum ResultItem {
    /// A batch of the result, with the columns of the plan.
    Batch(RecordBatch),
    /// The signed receipt: the last item of a complete result (REC-11.4). A result received
    /// without it is not valid.
    Receipt(SignedReceipt),
    /// The explicit error that ends an incomplete result, without a receipt (REC-11.5,
    /// REC-11.6, RCP-1.2).
    Error(ErrorDocument),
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
            Self::Receipt(receipt) => formatter.debug_tuple("Receipt").field(receipt).finish(),
            Self::Error(error) => formatter.debug_tuple("Error").field(error).finish(),
        }
    }
}

/// The result of one request, as it passes. Dropping it cancels the execution in the data
/// store, unless other requests share it (REC-9.3), and the request is recorded as cancelled by the client (REC-12.1, REC-12.2).
#[derive(Debug)]
pub struct ResultStream {
    request_id: RequestId,
    columns: ResultColumns,
    items: mpsc::Receiver<ResultItem>,
    withdrawal: Withdrawal,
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
        items: mpsc::Receiver<ResultItem>,
        withdrawal: Withdrawal,
    ) -> Self {
        Self {
            request_id,
            columns,
            items,
            withdrawal,
        }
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

    /// The next item, or `None` after the receipt or the error.
    pub async fn next(&mut self) -> Option<ResultItem> {
        self.items.recv().await
    }
}

impl Drop for ResultStream {
    fn drop(&mut self) {
        self.withdrawal.withdraw();
    }
}
