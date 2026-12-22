//! Forwarding the audit log to the security system (AUD-8.6 to AUD-8.9).
//!
//! A [`Forwarder`] runs apart from the requests, as a task of its own: it reads the confirmed
//! records of each chain after the last one the receiver accepted, and hands them to an
//! [`AuditDestination`] in batches of at most `batch_max_records`, in order of sequence numbers
//! (AUD-8.8). After each accepted batch it stores the last sequence number in the durable place
//! at `audit-forward/<chain_id>.json`, so that after a restart it sends again from the record
//! after that one. A failed round waits 1 second, then twice as long each time, up to 60 seconds
//! (AUD-8.9), through the waits of the audit log. After 5 minutes without an accepted batch the
//! alarm `audit_forward_failed` opens, and it closes when a batch is accepted again: each change
//! is a `system` record of this chain, `asked.action = "alarm"` with the type as its target and
//! `outcome.alarm` `open` or `closed` (OPS-5.7), and the opening is counted on
//! `accipiter_alarms_total`. A record that cannot be written is tried again at the next step. A request
//! never waits for forwarding (AUD-8.6).
//!
//! The chains are the chain of this replica, which is followed for as long as it runs, and every
//! other chain found in the durable place at the first round, which is forwarded up to its last
//! record: the chains of earlier starts, whose records may still wait (AUD-8.8). The forwarder
//! wakes each time the store confirms a group of this replica.

mod alarm;
mod cursor;
mod settings;

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{AuditWait, Clock, ObjectStore, PortFuture};

use crate::confirmed::{ConfirmedRecord, chains, records_after};
use crate::group::Body;
use crate::log::confirmed;
use crate::record;
use crate::writer::{Joining, Writer};
use cursor::Cursor;
pub(crate) use cursor::{PREFIX as CURSORS, is_cursor};

pub use alarm::{FORWARD_FAILED_ALARM, ForwardStatus};
pub use settings::{DEFAULT_BATCH_MAX_RECORDS, ForwardSettings};

use alarm::ForwardAlarm;
use settings::{FIRST_RETRY, next_retry};

/// The receiver did not accept a batch: it rejected it or did not answer (AUD-8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchRefused;

/// The security system that receives the forwarded records (AUD-8.7).
pub trait AuditDestination: Send + Sync {
    /// Sends `batch`, in its order, and answers once the receiver accepted it.
    ///
    /// # Errors
    ///
    /// [`BatchRefused`] when the receiver rejected it or did not answer.
    fn send<'a>(&'a self, batch: &'a [ConfirmedRecord])
    -> PortFuture<'a, Result<(), BatchRefused>>;
}

/// A round that did not reach the end of every chain.
struct RoundFailed;

/// Forwards the audit log of a replica to an [`AuditDestination`].
pub struct Forwarder<S, C, W, D> {
    writer: Arc<Writer<S, C, W>>,
    destination: D,
    settings: ForwardSettings,
    /// The chains still to forward; `None` until the durable place is listed.
    chains: Option<Vec<Cursor>>,
    retry: Duration,
    alarm: ForwardAlarm,
    /// The changes of the alarm not yet recorded, `true` for an opening, in order.
    unrecorded: Vec<bool>,
}

impl<S, C, W, D> std::fmt::Debug for Forwarder<S, C, W, D> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Forwarder")
            .field("chain_id", &self.writer.chain_id)
            .finish_non_exhaustive()
    }
}

impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static, D: AuditDestination>
    Forwarder<S, C, W, D>
{
    /// The forwarder of the chain written by `writer`, to `destination`.
    pub(crate) fn new(
        writer: Arc<Writer<S, C, W>>,
        destination: D,
        settings: ForwardSettings,
    ) -> Self {
        Self {
            writer,
            destination,
            settings,
            chains: None,
            retry: FIRST_RETRY,
            alarm: ForwardAlarm::default(),
            unrecorded: Vec::new(),
        }
    }

    /// Whether the alarm `audit_forward_failed` is open, read while the forwarder runs.
    #[must_use]
    pub fn status(&self) -> ForwardStatus {
        self.alarm.status()
    }

    /// Forwards for as long as the replica runs: it never returns.
    pub async fn run(mut self) {
        loop {
            self.step().await;
        }
    }

    /// One round, then the wait before the next: until the store confirms another group after
    /// a round that reached the end of every chain, or the delay of AUD-8.9 after one that did
    /// not.
    pub async fn step(&mut self) {
        let outcome = self.round().await;
        if outcome.is_err() && self.alarm.failed(self.writer.clock.now_monotonic()) {
            self.unrecorded.push(true);
        }
        self.record_alarm().await;
        if outcome.is_ok() {
            self.retry = FIRST_RETRY;
            self.writer.confirmed.notified().await;
        } else {
            self.writer.wait.wait(self.retry).await;
            self.retry = next_retry(self.retry);
        }
    }

    /// Records the changes of the alarm, in order, until one cannot be written (OPS-5.7).
    async fn record_alarm(&mut self) {
        while let Some(&open) = self.unrecorded.first() {
            let Ok(body) = record::alarm(FORWARD_FAILED_ALARM, open) else {
                return;
            };
            if confirmed(&self.writer, Some(Body::clear(body)), Joining::Open)
                .await
                .is_err()
            {
                return;
            }
            self.unrecorded.remove(0);
        }
    }

    /// Sends what waits in every chain, the chain of this replica last.
    async fn round(&mut self) -> Result<(), RoundFailed> {
        let mut cursors = match self.chains.take() {
            Some(cursors) => cursors,
            None => self.discover().await?,
        };
        let mut outcome = Ok(());
        let mut kept = Vec::with_capacity(cursors.len());
        for mut cursor in cursors.drain(..) {
            let own = cursor.chain_id == self.writer.chain_id;
            if outcome.is_ok() {
                match self.forward_chain(&mut cursor).await {
                    Ok(()) if !own => continue,
                    Ok(()) => {}
                    Err(failed) => outcome = Err(failed),
                }
            }
            kept.push(cursor);
        }
        self.chains = Some(kept);
        outcome
    }

    /// The cursor of every chain in the durable place, and of the chain of this replica, which
    /// comes last.
    async fn discover(&self) -> Result<Vec<Cursor>, RoundFailed> {
        let store = &self.writer.store;
        let own = &self.writer.chain_id;
        let mut found: Vec<RequestId> = chains(store).await.map_err(|_| RoundFailed)?;
        found.retain(|chain_id| chain_id != own);
        found.push(*own);
        let mut cursors = Vec::with_capacity(found.len());
        for chain_id in found {
            cursors.push(
                Cursor::load(store, chain_id)
                    .await
                    .map_err(|_| RoundFailed)?,
            );
        }
        Ok(cursors)
    }

    /// Sends the records of one chain after its cursor, batch after batch, until none waits.
    async fn forward_chain(&mut self, cursor: &mut Cursor) -> Result<(), RoundFailed> {
        let limit = self.settings.batch_max_records();
        loop {
            let batch = records_after(&self.writer.store, &cursor.chain_id, cursor.accepted, limit)
                .await
                .map_err(|_| RoundFailed)?;
            let Some(last) = batch.last() else {
                return Ok(());
            };
            let last = last.seq.get();
            self.destination
                .send(&batch)
                .await
                .map_err(|BatchRefused| RoundFailed)?;
            if self.alarm.accepted() {
                self.unrecorded.push(false);
            }
            cursor.accepted = last;
            cursor
                .store(&self.writer.store)
                .await
                .map_err(|_| RoundFailed)?;
        }
    }
}
