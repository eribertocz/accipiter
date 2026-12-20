//! The writer of a chain: records join a group, and one group at a time is written (AUD-6.3,
//! AUD-6.5).
//!
//! Records join the waiting queue in order. The first record that finds no writer starts one, a
//! task of the runtime, which waits `group_commit_ms` and then writes groups one after the other
//! while records wait. Because the writer is a task of its own, a write in flight ends even when
//! the requests that wait for it give up (AUD-6.6). The sealed part of each record is encrypted
//! when its group is written, with the key of the period of the group's instant and its position
//! in the chain (AUD-5.2a, AUD-5.2b); a key that cannot be had fails the group like an
//! unavailable store (AUD-1.2).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::runtime::Handle;
use tokio::sync::{Notify, oneshot};

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditError, AuditWait, Clock, ConditionalWrite, ObjectKey, ObjectStore, RecordPosition,
};

use crate::chain::Position;
use crate::floods::Floods;
use crate::group::Body;
use crate::period_keys::PeriodKeys;
use crate::sealing::{PeriodSealer, Sealing};
use crate::settings::GroupCommit;
use crate::time::period;
use crate::{group, record};

/// What a record that joined a group is answered: where it is once confirmed, or `None` for a
/// wait on the start-up record alone.
pub(crate) type Reply = Result<Option<RecordPosition>, AuditError>;

/// A record waiting for its group, or a wait on the start-up record when `body` is `None`.
struct Joined {
    body: Option<Body>,
    reply: oneshot::Sender<Reply>,
}

/// The records waiting for a group, and where the next group goes.
struct Queue {
    /// Where the next group goes. It moves only when the store confirms a group, or when it
    /// holds a group of an earlier attempt (AUD-6.5).
    next: Position,
    waiting: VecDeque<Joined>,
    /// Whether a writer task runs.
    writing: bool,
    /// Whether the final record joined: the chain is closed and takes no other (AUD-6.4).
    closed: bool,
}

/// How a record joins the waiting queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Joining {
    /// Any record, while the chain is open.
    Open,
    /// The final record: no record joins after it (AUD-6.4).
    Final,
}

/// The chain of one replica and what writes it.
pub(crate) struct Writer<S, C, W> {
    pub(crate) store: S,
    pub(crate) clock: C,
    pub(crate) wait: W,
    pub(crate) chain_id: RequestId,
    pub(crate) settings: GroupCommit,
    pub(crate) keys: PeriodKeys,
    /// The rejections counted per origin, code and minute, not yet written (AUD-2.3).
    pub(crate) floods: Mutex<Floods>,
    /// Woken each time the store confirms a group, for forwarding (AUD-8.6).
    pub(crate) confirmed: Notify,
    queue: Mutex<Queue>,
    ready: AtomicBool,
}

impl<S, C, W> Writer<S, C, W> {
    /// The waiting records and the position of the chain, held only between writes.
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Resets the writer when its task is dropped before it ends, so that the next record starts a
/// new one.
struct Running<'a, S, C, W> {
    writer: &'a Writer<S, C, W>,
    ended: bool,
}

impl<S, C, W> Drop for Running<'_, S, C, W> {
    fn drop(&mut self) {
        if !self.ended {
            self.writer.queue().writing = false;
        }
    }
}

impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> Writer<S, C, W> {
    /// The writer of the chain `chain_id`, from its first record, sealing with `sealing`.
    pub(crate) fn new(
        store: S,
        clock: C,
        wait: W,
        chain_id: RequestId,
        settings: GroupCommit,
        sealing: Sealing,
    ) -> Self {
        Self {
            store,
            clock,
            wait,
            chain_id,
            settings,
            keys: PeriodKeys::new(sealing),
            floods: Mutex::new(Floods::default()),
            confirmed: Notify::new(),
            queue: Mutex::new(Queue {
                next: Position::first(),
                waiting: VecDeque::new(),
                writing: false,
                closed: false,
            }),
            ready: AtomicBool::new(false),
        }
    }

    /// Whether the start-up record, the first of the chain, is confirmed (AUD-6.2).
    pub(crate) fn started(&self) -> bool {
        self.queue().next != Position::first()
    }

    /// Whether the last write was confirmed (AUD-1.2).
    pub(crate) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Marks the log not ready and returns the failure of an unconfirmed record (AUD-1.2).
    pub(crate) fn unavailable(&self) -> AuditError {
        self.ready.store(false, Ordering::Release);
        AuditError::Unavailable
    }

    /// Adds `body` to the waiting group, after every record that joined before it, and starts
    /// a writer if none runs (AUD-6.3). The final record closes the chain (AUD-6.4).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] once the chain is closed; [`AuditError::Internal`] outside a
    /// runtime, where no writer can run.
    pub(crate) fn join(
        self: &Arc<Self>,
        body: Option<Body>,
        joining: Joining,
    ) -> Result<oneshot::Receiver<Reply>, AuditError> {
        let runtime = Handle::try_current().map_err(|_| AuditError::Internal)?;
        let (reply, receiver) = oneshot::channel();
        let start = {
            let mut queue = self.queue();
            if queue.closed {
                return Err(AuditError::Unavailable);
            }
            queue.closed = joining == Joining::Final;
            queue.waiting.push_back(Joined { body, reply });
            !std::mem::replace(&mut queue.writing, true)
        };
        if start {
            runtime.spawn(Arc::clone(self).run());
        }
        Ok(receiver)
    }

    /// The writer task: it waits `group_commit_ms` after the first record, then writes groups
    /// while records wait (AUD-6.3).
    async fn run(self: Arc<Self>) {
        let mut running = Running {
            writer: &self,
            ended: false,
        };
        self.wait.wait(self.settings.delay()).await;
        while let Some(group) = self.take_group() {
            self.write_group(group).await;
        }
        running.ended = true;
    }

    /// The next group, in the order its records joined: at most `group_max_records` records,
    /// the start-up record counted when the chain has not started. A record whose request no
    /// longer waits is left out. `None`, and the writer ends, when no record waits.
    fn take_group(&self) -> Option<Vec<Joined>> {
        let mut queue = self.queue();
        let startup = usize::from(queue.next == Position::first());
        let mut room = self.settings.max_records().get().saturating_sub(startup);
        let mut group = Vec::new();
        while let Some(front) = queue.waiting.front() {
            if front.body.is_some() {
                if room == 0 {
                    break;
                }
                room -= 1;
            }
            if let Some(joined) = queue.waiting.pop_front()
                && !joined.reply.is_closed()
            {
                group.push(joined);
            }
        }
        if group.is_empty() {
            queue.writing = false;
            return None;
        }
        Some(group)
    }

    /// Answers each record of `group` once its write ends (AUD-1.1, AUD-6.5).
    async fn write_group(&self, group: Vec<Joined>) {
        let outcome = self.write_bodies(&group).await;
        let mut positions = outcome
            .as_ref()
            .map_or_else(|_| Vec::new(), Clone::clone)
            .into_iter();
        for joined in group {
            let reply = match (&outcome, &joined.body) {
                (Err(error), _) => Err(*error),
                (Ok(_), None) => Ok(None),
                (Ok(_), Some(_)) => positions.next().map(Some).ok_or(AuditError::Internal),
            };
            let _ = joined.reply.send(reply);
        }
    }

    /// Writes the records of `group`, after the start-up record while the chain has not
    /// started, at the current position, only if absent (AUD-1.3). A position that holds a group
    /// of an earlier attempt is passed, and the group is written after it (AUD-6.5). Answers
    /// where each record of `group` is, in order.
    async fn write_bodies(&self, group: &[Joined]) -> Result<Vec<RecordPosition>, AuditError> {
        loop {
            let start = self.queue().next.clone();
            let startup = start == Position::first();
            let mut bodies = Vec::with_capacity(group.len().saturating_add(1));
            if startup {
                bodies.push(Body::clear(record::startup()?));
            }
            bodies.extend(group.iter().filter_map(|joined| joined.body.clone()));
            if bodies.is_empty() {
                return Ok(Vec::new());
            }
            let recorded_at = self.clock.now_utc();
            let period_sealer = self.sealer(&bodies, recorded_at).await?;
            let written = group::seal(
                bodies,
                &self.chain_id,
                &start,
                recorded_at,
                period_sealer.as_ref(),
            )?;
            match self.store.create(&written.key, written.bytes).await {
                Ok(ConditionalWrite::Written(_)) => {
                    self.queue().next = written.next;
                    self.ready.store(true, Ordering::Release);
                    self.confirmed.notify_one();
                    let first = start.seq.saturating_add(u64::from(startup));
                    let positions = (0_u64..)
                        .zip(written.hashes.into_iter().skip(usize::from(startup)))
                        .map(|(offset, hash)| RecordPosition {
                            chain_id: self.chain_id.to_string(),
                            seq: first.saturating_add(offset),
                            hash,
                            recorded_at,
                        })
                        .collect();
                    return Ok(positions);
                }
                Ok(ConditionalWrite::Rejected) => {
                    let after = self.earlier_attempt(&written.key, &start).await?;
                    self.queue().next = after;
                    self.ready.store(true, Ordering::Release);
                    self.confirmed.notify_one();
                }
                Err(_) => return Err(self.unavailable()),
            }
        }
    }

    /// The key of the period of `recorded_at`, when one of `bodies` has something to seal
    /// (AUD-5.1, AUD-5.2a). A key that cannot be read, unwrapped or stored fails the group like
    /// an unavailable store (AUD-1.2).
    async fn sealer(
        &self,
        bodies: &[Body],
        recorded_at: accipiter_ports::UtcTimestamp,
    ) -> Result<Option<PeriodSealer<'_>>, AuditError> {
        if bodies.iter().all(|body| body.sealed.is_none()) {
            return Ok(None);
        }
        let period = period(recorded_at);
        let key = self
            .keys
            .key(&self.store, &period)
            .await
            .map_err(|_| self.unavailable())?;
        Ok(Some(PeriodSealer {
            period,
            key,
            randomness: self.keys.sealing.randomness.as_ref(),
        }))
    }

    /// The position after the group already at `key`, when an earlier attempt of this chain
    /// wrote it at `start`. Anything else there is never overwritten (AUD-1.3), and the log
    /// stays unavailable.
    async fn earlier_attempt(
        &self,
        key: &ObjectKey,
        start: &Position,
    ) -> Result<Position, AuditError> {
        let stored = self
            .store
            .read(key)
            .await
            .map_err(|_| self.unavailable())?
            .ok_or_else(|| self.unavailable())?;
        group::earlier_attempt(&stored.bytes, &self.chain_id, start)
            .ok_or_else(|| self.unavailable())
    }
}
