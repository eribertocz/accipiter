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
//!
//! A chain whose next object cannot be read waits for the next retry, and the others go on
//! meanwhile. The alarm does not close while it waits.

mod alarm;
mod cursor;
mod settings;

use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{AuditWait, Clock, ObjectStore, PortFuture};
use tokio::sync::Notify;

use crate::confirmed::{ConfirmedRecord, chains, records_after};
use crate::group::Body;
use crate::log::confirmed;
use crate::reading::ChainReadFailure;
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

/// Why a chain was not sent up to its last record.
enum ChainFailed {
    /// Its next object cannot be read, which does not stop the others (AUD-8.8).
    Unreadable,
    /// The store or the receiver failed, for every chain.
    Everything,
}

/// What a round sends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Round {
    /// What waits in every chain.
    Whole,
    /// What waits in the chains that read in the last whole round.
    Readable,
}

/// Forwards the audit log of a replica to an [`AuditDestination`].
pub struct Forwarder<S, C, W, D> {
    writer: Arc<Writer<S, C, W>>,
    destination: D,
    settings: ForwardSettings,
    /// The chains still to forward; `None` until the durable place is listed.
    chains: Option<Vec<Cursor>>,
    /// Those of them whose next object could not be read the last time.
    unreadable: Vec<RequestId>,
    /// Whether the last round failed only because of chains that cannot be read.
    only_unreadable: bool,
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
            unreadable: Vec::new(),
            only_unreadable: false,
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
        let outcome = self.round(Round::Whole).await;
        if outcome.is_err() && self.alarm.failed(self.writer.clock.now_monotonic()) {
            self.unrecorded.push(true);
        }
        self.record_alarm().await;
        if outcome.is_ok() {
            self.retry = FIRST_RETRY;
            self.writer.confirmed.notified().await;
        } else {
            self.until_retry().await;
            self.retry = next_retry(self.retry);
        }
    }

    /// Waits the delay of AUD-8.9. When the round failed only because of chains that cannot be
    /// read, what this replica confirms meanwhile is sent at once; if that fails too, it waits as
    /// the rest does.
    async fn until_retry(&mut self) {
        let writer = Arc::clone(&self.writer);
        let mut delay = writer.wait.wait(self.retry);
        let mut goes_on = self.only_unreadable;
        while confirmed_before(&mut delay, goes_on.then_some(&writer.confirmed)).await {
            goes_on = self.round(Round::Readable).await.is_ok();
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

    /// Sends what waits in the chains of `round`, the chain of this replica last. A chain that
    /// cannot be read does not stop the others, but the round fails.
    async fn round(&mut self, round: Round) -> Result<(), RoundFailed> {
        let cursors = match self.chains.take() {
            Some(cursors) => cursors,
            None => self.discover().await?,
        };
        let mut failed = false;
        let mut kept = Vec::with_capacity(cursors.len());
        for mut cursor in cursors {
            let skipped = round == Round::Readable && self.unreadable.contains(&cursor.chain_id);
            if !failed && !skipped {
                match self.forward_chain(&mut cursor).await {
                    Ok(()) if cursor.chain_id != self.writer.chain_id => continue,
                    Ok(()) | Err(ChainFailed::Unreadable) => {}
                    Err(ChainFailed::Everything) => failed = true,
                }
            }
            kept.push(cursor);
        }
        self.chains = Some(kept);
        let waits = round == Round::Whole && !self.unreadable.is_empty();
        self.only_unreadable = waits && !failed;
        if failed || waits {
            Err(RoundFailed)
        } else {
            Ok(())
        }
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
    async fn forward_chain(&mut self, cursor: &mut Cursor) -> Result<(), ChainFailed> {
        let limit = self.settings.batch_max_records();
        loop {
            let store = &self.writer.store;
            let read = records_after(store, &cursor.chain_id, cursor.accepted, limit).await;
            if let Err(ChainReadFailure::Unavailable) = read {
                return Err(ChainFailed::Everything);
            }
            self.unreadable.retain(|chain| *chain != cursor.chain_id);
            let Ok(batch) = read else {
                self.unreadable.push(cursor.chain_id);
                return Err(ChainFailed::Unreadable);
            };
            let Some(last) = batch.last() else {
                return Ok(());
            };
            let last = last.seq.get();
            self.destination
                .send(&batch)
                .await
                .map_err(|BatchRefused| ChainFailed::Everything)?;
            if self.alarm.accepted(!self.unreadable.is_empty()) {
                self.unrecorded.push(false);
            }
            cursor.accepted = last;
            cursor
                .store(&self.writer.store)
                .await
                .map_err(|_| ChainFailed::Everything)?;
        }
    }
}

/// Whether `confirmed` is notified before `delay` ends; without it, never.
async fn confirmed_before(delay: &mut PortFuture<'_, ()>, confirmed: Option<&Notify>) -> bool {
    let mut notified = std::pin::pin!(async {
        match confirmed {
            Some(confirmed) => confirmed.notified().await,
            None => std::future::pending().await,
        }
    });
    std::future::poll_fn(|context| {
        if delay.as_mut().poll(context).is_ready() {
            return Poll::Ready(false);
        }
        notified.as_mut().poll(context).map(|()| true)
    })
    .await
}
