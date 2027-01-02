//! The batches of a result on their way to one client: sent as they come, or held until the result
//! is complete for `json`, with the limits of who asks applied to a stored one (REC-2.8,
//! CCH-2.4a). Those of an execution that the client does not take in time go through the spool
//! (LIM-7.1).

use std::collections::VecDeque;
use std::sync::Arc;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_contracts::common::ResultFormat;
use accipiter_ports::{CachedResult, ExecutionFailure, ExecutionLimits, MemoryHold};
use arrow::array::RecordBatch;
use tokio::sync::mpsc::Permit;

use super::super::outlet::{CHANNEL_CAPACITY, Outlet};
use super::super::sharing::{Failure, PassedBatch};
use super::super::stream::ResultItem;
use super::overflow::Overflow;
use super::patience::Patience;
use super::{Run, Stopped};

/// The most rows a result in the `json` format may have (REC-2.8) **[Default]**.
pub(in crate::query) const JSON_MAXIMUM_ROWS: u64 = 10_000;

/// The passage of the batches of one result to its client.
pub(super) struct Passage<'a> {
    run: &'a Run<'a>,
    format: ResultFormat,
    rows: u64,
    /// The batches of a `json` result, held until it is known complete (REC-2.8).
    held: Vec<PassedBatch>,
    /// The rows handed to the client (API-6.1).
    sent_rows: u64,
    /// The bytes of the batches handed to the client, as LIM-6.2 counts them (API-6.1).
    sent_bytes: u64,
    /// The batches handed to the client.
    sent: u64,
    /// How long the execution may still wait for the client.
    patience: Patience,
    /// The batches that wait in the spool, since the first that the client did not take in time.
    overflow: Option<Overflow>,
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
    /// Keeps the memory until every item of `outlet` was received, or its client went away.
    pub(super) async fn release(self, outlet: &Outlet) {
        if self.stored.is_some() || self.last.iter().any(Option::is_some) {
            outlet.received().await;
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
    pub(super) fn new(format: ResultFormat, run: &'a Run<'a>) -> Self {
        Self {
            run,
            format,
            rows: 0,
            held: Vec::new(),
            sent_rows: 0,
            sent_bytes: 0,
            sent: 0,
            patience: Patience::new(run.grace),
            overflow: None,
            in_use: InUse::default(),
        }
    }

    /// Takes `batch` of a result in progress: it is sent to the client, or held for `json`.
    ///
    /// # Errors
    ///
    /// `ACC_REC_RESULT_FORMAT_TOO_LARGE` for too many rows in `json`, the code of a spool that
    /// cannot be written (LIM-7.2a), or the request withdrew.
    pub(super) async fn take(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        self.count_rows(&batch.batch)?;
        match self.format {
            ResultFormat::Json => {
                self.held.push(batch.kept());
                Ok(())
            }
            ResultFormat::Arrow => self.pass(batch).await,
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

    /// Hands `batch`, of an execution, to the client if it takes it in time, and otherwise writes
    /// it to the spool, after those that already wait there (LIM-7.1).
    async fn pass(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        let (Some(spools), None) = (self.run.spools, &self.overflow) else {
            return match &mut self.overflow {
                Some(overflow) => {
                    overflow.write(batch).await?;
                    self.forward_if_room().await
                }
                None => self.send(batch).await,
            };
        };
        let Some(room) = self.room_in_time().await? else {
            let mut overflow = Overflow::open(Arc::clone(spools)).await?;
            overflow.write(batch).await?;
            self.overflow = Some(overflow);
            return Ok(());
        };
        self.hand(room, batch);
        Ok(())
    }

    /// Room for one more batch, if the client makes it in time, by the bytes handed to it.
    async fn room_in_time(&mut self) -> Result<Option<Permit<'a, ResultItem>>, Stopped> {
        if let Ok(room) = self.run.outlet.items().try_reserve() {
            return Ok(Some(room));
        }
        let clock = &self.run.components.clock;
        let since = clock.now_monotonic();
        let left = self.patience.left(self.sent_bytes);
        let room = tokio::select! {
            biased;
            room = self.room() => Some(room?),
            () = self.run.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
            () = tokio::time::sleep(left) => None,
        };
        let waited = clock.now_monotonic().duration_since(since);
        self.patience.waited(waited);
        Ok(room)
    }

    /// Room for one more batch, once the client makes it.
    ///
    /// # Errors
    ///
    /// The client went away.
    pub(super) async fn room(&self) -> Result<Permit<'a, ResultItem>, Stopped> {
        let room = self.run.outlet.items().reserve().await;
        room.map_err(|_| Stopped::Withdrawn)
    }

    /// Hands `batch` to the client, once it makes room for it, and counts it as sent.
    ///
    /// # Errors
    ///
    /// The client went away, or the request withdrew meanwhile.
    pub(super) async fn send(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        let room = self.room_or_withdrawal().await?;
        self.hand(room, batch);
        Ok(())
    }

    /// Hands the next `bytes` of a file to the client, once it makes room for them.
    ///
    /// # Errors
    ///
    /// As [`Passage::send`].
    pub(super) async fn send_bytes(&mut self, bytes: Vec<u8>) -> Result<(), Stopped> {
        let room = self.room_or_withdrawal().await?;
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        room.send(ResultItem::Bytes(bytes));
        self.count_sent(0, count);
        self.in_use.sent(None);
        Ok(())
    }

    /// Hands `batch` to the client in `room`.
    fn hand(&mut self, room: Permit<'_, ResultItem>, batch: PassedBatch) {
        room.send(ResultItem::Batch(batch.batch.clone()));
        self.count_sent(rows_of(&batch.batch), batch.bytes);
        self.in_use.sent(batch.taken());
    }

    async fn room_or_withdrawal(&self) -> Result<Permit<'a, ResultItem>, Stopped> {
        tokio::select! {
            biased;
            room = self.room() => room,
            () = self.run.withdrawal.withdrawn() => Err(Stopped::Withdrawn),
        }
    }

    /// Whether some batch waits in the spool.
    pub(super) fn is_behind(&self) -> bool {
        self.overflow.as_ref().is_some_and(Overflow::is_waiting)
    }

    /// Hands the first batch of the spool to the client in `room`.
    ///
    /// # Errors
    ///
    /// The code of a spool that cannot be read (LIM-7.2a).
    pub(super) async fn forward(&mut self, room: Permit<'_, ResultItem>) -> Result<(), Stopped> {
        let read = match &mut self.overflow {
            Some(overflow) => overflow.read().await?,
            None => None,
        };
        if let Some((batch, bytes)) = read {
            let rows = rows_of(&batch);
            room.send(ResultItem::Batch(batch));
            self.count_sent(rows, bytes);
            self.in_use.sent(None);
        }
        Ok(())
    }

    /// As [`Passage::forward`], once the client makes room.
    ///
    /// # Errors
    ///
    /// As [`Passage::forward`] and [`Passage::send`].
    pub(super) async fn forward_when_room(&mut self) -> Result<(), Stopped> {
        let room = self.room_or_withdrawal().await?;
        self.forward(room).await
    }

    /// As [`Passage::forward`], if there is room now.
    async fn forward_if_room(&mut self) -> Result<(), Stopped> {
        match self.run.outlet.items().try_reserve() {
            Ok(room) => self.forward(room).await,
            Err(_) => Ok(()),
        }
    }

    /// Waits until the client took every batch sent, so that a client that stops before the end
    /// never has a complete result recorded (LIM-7.3).
    ///
    /// # Errors
    ///
    /// The request withdrew meanwhile.
    pub(super) async fn all_taken(&self) -> Result<(), Stopped> {
        tokio::select! {
            biased;
            () = self.run.outlet.taken(self.sent) => Ok(()),
            () = self.run.withdrawal.withdrawn() => Err(Stopped::Withdrawn),
        }
    }

    /// Deletes the spool, if there is one: the request ends (LIM-7.2).
    pub(super) async fn delete_spool(&mut self) {
        if let Some(overflow) = self.overflow.take() {
            overflow.delete().await;
        }
    }

    fn count_sent(&mut self, rows: u64, bytes: u64) {
        self.sent = self.sent.saturating_add(1);
        self.sent_rows = self.sent_rows.saturating_add(rows);
        self.sent_bytes = self.sent_bytes.saturating_add(bytes);
    }

    /// The batches held for a complete `json` result (REC-2.8).
    pub(super) fn held(&mut self) -> Vec<PassedBatch> {
        std::mem::take(&mut self.held)
    }

    /// Whether data has left toward the client (SES-7.5).
    pub(super) const fn sent(&self) -> bool {
        self.sent > 0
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
