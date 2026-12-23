//! The batches of a result on their way to one client: sent as they come, or held until the result
//! is complete for `json`, with the limits of who asks applied to a stored one (REC-2.8,
//! CCH-2.4a).

use std::collections::VecDeque;
use std::sync::Arc;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_contracts::common::ResultFormat;
use accipiter_ports::{CachedResult, ExecutionFailure, ExecutionLimits, MemoryHold};
use arrow::array::RecordBatch;
use tokio::sync::mpsc;

use super::super::sharing::{Failure, PassedBatch};
use super::super::stream::ResultItem;
use super::super::withdrawal::Withdrawal;
use super::{CHANNEL_CAPACITY, Stopped};

/// The most rows a result in the `json` format may have (REC-2.8) **[Default]**.
const JSON_MAXIMUM_ROWS: u64 = 10_000;

/// The passage of the batches of one result to its client.
pub(super) struct Passage<'a> {
    items: &'a mpsc::Sender<ResultItem>,
    withdrawal: &'a Withdrawal,
    format: ResultFormat,
    rows: u64,
    /// The batches of a `json` result, held until it is known complete (REC-2.8).
    held: Vec<PassedBatch>,
    /// The rows handed to the client (API-6.1).
    sent_rows: u64,
    /// The bytes of the batches handed to the client, as LIM-6.2 counts them (API-6.1).
    sent_bytes: u64,
    /// Whether a batch was handed to the client (SES-7.5).
    sent: bool,
    in_use: InUse,
}

/// The memory of the cache that a client may still be reading: that of the last batches sent, and
/// the stored result they come from (CCH-5.3).
#[derive(Default)]
pub(super) struct InUse {
    last: VecDeque<Option<MemoryHold>>,
    stored: Option<Arc<CachedResult>>,
}

impl InUse {
    /// Keeps the memory until the client took every item of `items`, or went away.
    pub(super) async fn release(self, items: &mpsc::Sender<ResultItem>) {
        if self.stored.is_some() || self.last.iter().any(Option::is_some) {
            // Every place is free once the client took everything.
            let _ = items.reserve_many(CHANNEL_CAPACITY).await;
        }
    }

    /// Keeps the memory of the last batch sent. The one before the last [`CHANNEL_CAPACITY`] was
    /// taken, since the channel has no more places.
    fn sent(&mut self, hold: Option<MemoryHold>) {
        self.last.push_back(hold);
        if self.last.len() > CHANNEL_CAPACITY {
            self.last.pop_front();
        }
    }
}

impl<'a> Passage<'a> {
    pub(super) fn new(
        format: ResultFormat,
        items: &'a mpsc::Sender<ResultItem>,
        withdrawal: &'a Withdrawal,
    ) -> Self {
        Self {
            items,
            withdrawal,
            format,
            rows: 0,
            held: Vec::new(),
            sent_rows: 0,
            sent_bytes: 0,
            sent: false,
            in_use: InUse::default(),
        }
    }

    /// Takes `batch` of a result in progress: it is sent to the client, or held for `json`.
    ///
    /// # Errors
    ///
    /// `ACC_REC_RESULT_FORMAT_TOO_LARGE` for too many rows in `json`, or the request withdrew.
    pub(super) async fn take(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        self.count_rows(&batch.batch)?;
        match self.format {
            ResultFormat::Json => {
                self.held.push(batch.kept());
                Ok(())
            }
            ResultFormat::Arrow => self.send(batch).await,
        }
    }

    /// Checks the whole of `result` against `limits` before any of it leaves, batch by batch in
    /// the order in which an execution would find each limit (CCH-2.4a), and keeps it in use.
    ///
    /// # Errors
    ///
    /// The failure its execution would have had under `limits`.
    pub(super) fn admit_stored(
        &mut self,
        result: &Arc<CachedResult>,
        limits: &ExecutionLimits,
    ) -> Result<(), Stopped> {
        let mut bytes = limits.result_byte_count();
        for batch in &result.batches {
            let counted = self.count_rows(&batch.batch);
            if self.rows > limits.max_rows() {
                let failure = ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded);
                return Err(Failure::Execution(failure).into());
            }
            bytes.count_batch(batch.bytes).map_err(Failure::Limit)?;
            counted?;
        }
        self.in_use.stored = Some(Arc::clone(result));
        Ok(())
    }

    /// Hands `batch` to the client and counts it as sent.
    ///
    /// # Errors
    ///
    /// The client went away, or the request withdrew meanwhile.
    pub(super) async fn send(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        let rows = rows_of(&batch.batch);
        let bytes = batch.bytes;
        let item = ResultItem::Batch(batch.batch.clone());
        tokio::select! {
            biased;
            sent = self.items.send(item) => sent.map_err(|_| Stopped::ClientGone)?,
            () = self.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
        }
        self.in_use.sent(batch.taken());
        self.sent = true;
        self.sent_rows = self.sent_rows.saturating_add(rows);
        self.sent_bytes = self.sent_bytes.saturating_add(bytes);
        Ok(())
    }

    /// The batches held for a complete `json` result (REC-2.8).
    pub(super) fn held(&mut self) -> Vec<PassedBatch> {
        std::mem::take(&mut self.held)
    }

    /// Whether data has left toward the client (SES-7.5).
    pub(super) const fn sent(&self) -> bool {
        self.sent
    }

    /// The rows handed to the client (API-6.1).
    pub(super) const fn sent_rows(&self) -> u64 {
        self.sent_rows
    }

    /// The bytes handed to the client, as LIM-6.2 counts them (API-6.1).
    pub(super) const fn sent_bytes(&self) -> u64 {
        self.sent_bytes
    }

    /// The memory of the cache the client may still be reading.
    pub(super) fn into_in_use(self) -> InUse {
        self.in_use
    }

    fn count_rows(&mut self, batch: &RecordBatch) -> Result<(), Stopped> {
        self.rows = self.rows.saturating_add(rows_of(batch));
        if self.format == ResultFormat::Json && self.rows > JSON_MAXIMUM_ROWS {
            return Err(Failure::code(ErrorCode::RecResultFormatTooLarge).into());
        }
        Ok(())
    }
}

fn rows_of(batch: &RecordBatch) -> u64 {
    u64::try_from(batch.num_rows()).unwrap_or(u64::MAX)
}
