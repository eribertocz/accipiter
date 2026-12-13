//! The batches of a result as they pass through the core: counted against the limits, checked
//! against the plan and fingerprinted before they leave (REC-8.5, REC-11.4, REC-2.8, LIM-6.2).

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    Cancellation, ExecutionFailure, FingerprintFailure, ResultByteCount, ResultFingerprinter,
};
use arrow::array::{ArrayData, RecordBatch};
use tokio::sync::mpsc;

use super::super::admission::Admitted;
use super::super::failures;
use super::super::stream::ResultItem;
use super::Ending;

/// The most rows a result in the `json` format may have (REC-2.8) **[Default]**.
pub(super) const JSON_MAXIMUM_ROWS: u64 = 10_000;

/// The passage of the batches of one result.
pub(super) struct Passage {
    fingerprinter: Box<dyn ResultFingerprinter>,
    bytes: ResultByteCount,
    rows: u64,
    format: ResultFormat,
    /// The batches of a `json` result, held until it is known complete (REC-2.8).
    held: Vec<RecordBatch>,
    failure: Option<ErrorDocument>,
    client_gone: bool,
    /// The rows handed to the client (API-6.1).
    sent_rows: u64,
    /// The bytes of the batches handed to the client, as LIM-6.2 counts them (API-6.1).
    sent_bytes: u64,
    /// Whether a batch was handed to the client (SES-7.5).
    sent: bool,
    cancellation: Cancellation,
}

impl Passage {
    pub(super) fn new(
        fingerprinter: Box<dyn ResultFingerprinter>,
        admitted: &Admitted,
        cancellation: Cancellation,
    ) -> Self {
        Self {
            fingerprinter,
            bytes: admitted.limits.result_byte_count(),
            rows: 0,
            format: admitted.format,
            held: Vec::new(),
            failure: None,
            client_gone: false,
            sent_rows: 0,
            sent_bytes: 0,
            sent: false,
            cancellation,
        }
    }

    /// Takes `batch`: it is counted, checked and fingerprinted, then sent to the client, or held
    /// for a `json` result. Once the result failed or the client went away, batches are dropped
    /// while the execution stops.
    pub(super) async fn take(
        &mut self,
        batch: RecordBatch,
        items: &mpsc::Sender<ResultItem>,
        request_id: RequestId,
    ) {
        if self.failure.is_some() || self.client_gone {
            return;
        }
        if let Err(failure) = self.check(&batch, request_id) {
            self.failure = Some(*failure);
            self.cancellation.cancel();
            return;
        }
        match self.format {
            ResultFormat::Json => self.held.push(batch),
            ResultFormat::Arrow => {
                if !self.send(batch, items).await {
                    self.client_gone = true;
                    self.cancellation.cancel();
                }
            }
        }
    }

    fn check(
        &mut self,
        batch: &RecordBatch,
        request_id: RequestId,
    ) -> Result<(), Box<ErrorDocument>> {
        self.bytes
            .count_batch(buffer_bytes(batch))
            .map_err(|rejection| Box::new(failures::limit(rejection, request_id)))?;
        self.fingerprinter.add(batch).map_err(|failure| {
            Box::new(match failure {
                FingerprintFailure::ResultSchemaMismatch => failures::schema_mismatch(request_id),
                FingerprintFailure::Internal => failures::code(ErrorCode::Internal, request_id),
            })
        })?;
        let rows = u64::try_from(batch.num_rows()).unwrap_or(u64::MAX);
        self.rows = self.rows.saturating_add(rows);
        if self.format == ResultFormat::Json && self.rows > JSON_MAXIMUM_ROWS {
            return Err(Box::new(failures::code(
                ErrorCode::RecResultFormatTooLarge,
                request_id,
            )));
        }
        Ok(())
    }

    /// How the request ended, once the execution returned `outcome`.
    pub(super) fn ending(
        &mut self,
        outcome: Result<(), ExecutionFailure>,
        request_id: RequestId,
    ) -> Ending {
        if let Some(failure) = self.failure.take() {
            return Ending::Failed(failure);
        }
        match outcome {
            _ if self.client_gone => Ending::Cancelled,
            Ok(()) => Ending::Complete,
            Err(ExecutionFailure::Cancelled) => Ending::Cancelled,
            Err(failure) => Ending::Failed(failures::execution(&failure, request_id)),
        }
    }

    /// Sends the batches held for a complete `json` result (REC-2.8).
    pub(super) async fn flush(&mut self, items: &mpsc::Sender<ResultItem>) -> Ending {
        for batch in std::mem::take(&mut self.held) {
            if !self.send(batch, items).await {
                return Ending::Cancelled;
            }
        }
        Ending::Complete
    }

    /// Hands `batch` to the client and counts it as sent; `false` when the client went away.
    async fn send(&mut self, batch: RecordBatch, items: &mpsc::Sender<ResultItem>) -> bool {
        let rows = u64::try_from(batch.num_rows()).unwrap_or(u64::MAX);
        let bytes = buffer_bytes(&batch);
        if items.send(ResultItem::Batch(batch)).await.is_err() {
            return false;
        }
        self.sent = true;
        self.sent_rows = self.sent_rows.saturating_add(rows);
        self.sent_bytes = self.sent_bytes.saturating_add(bytes);
        true
    }

    /// Whether no data has left toward the client and the result neither failed in the core nor
    /// lost its client: what a retry requires (SES-7.5).
    pub(super) const fn nothing_left(&self) -> bool {
        !self.sent && self.failure.is_none() && !self.client_gone
    }

    /// Whether the client went away while batches were handed to it (REC-12.1).
    pub(super) const fn client_gone(&self) -> bool {
        self.client_gone
    }

    /// The rows handed to the client (API-6.1).
    pub(super) const fn sent_rows(&self) -> u64 {
        self.sent_rows
    }

    /// The bytes handed to the client, as LIM-6.2 counts them (API-6.1).
    pub(super) const fn sent_bytes(&self) -> u64 {
        self.sent_bytes
    }

    /// The rows that passed.
    pub(super) const fn rows(&self) -> u64 {
        self.rows
    }

    /// The result bytes counted (LIM-6.2).
    pub(super) const fn bytes(&self) -> u64 {
        self.bytes.counted()
    }

    /// The fingerprint of the rows that passed (REC-11.4).
    pub(super) fn fingerprint(&self) -> String {
        self.fingerprinter.finish()
    }
}

/// The bytes of `batch` as LIM-6.2 counts them: the sum of the lengths of its buffers.
fn buffer_bytes(batch: &RecordBatch) -> u64 {
    batch
        .columns()
        .iter()
        .map(|column| data_bytes(&column.to_data()))
        .fold(0, u64::saturating_add)
}

fn data_bytes(data: &ArrayData) -> u64 {
    let own = data
        .buffers()
        .iter()
        .map(arrow::buffer::Buffer::len)
        .chain(data.nulls().map(|nulls| nulls.buffer().len()))
        .map(|length| u64::try_from(length).unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add);
    data.child_data()
        .iter()
        .map(data_bytes)
        .fold(own, u64::saturating_add)
}
