//! The audit log of one replica: one chain, written one record at a time (AUD-1, AUD-6.2).

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};
use tokio::sync::Mutex;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, Clock, ConditionalWrite, ObjectKey, ObjectStore,
    PortFuture, Randomness, ReadinessProbe, RecordPosition, generate_request_id,
};

use crate::chain::{self, Position};
use crate::record;

/// The state of the chain, held while a record is written so that records get consecutive
/// positions with no gap.
#[derive(Debug)]
struct Chain {
    /// Where the next record goes. It moves only when the store confirms a record, so a failed
    /// position is reused by the next record.
    next: Position,
    /// Whether the start-up record, the first of the chain, is confirmed (AUD-6.2).
    started: bool,
}

/// How a write at the current position ended.
enum Written {
    /// The store confirmed the record, at this position.
    Confirmed(RecordPosition),
    /// The position already held the record of an earlier attempt whose confirmation was lost;
    /// the chain moved past it and the record was not written.
    EarlierAttempt,
}

/// The audit component of one replica (AUD-1.5): it alone writes the audit log, through the
/// storage interface of the durable place (AUD-1.6).
#[derive(Debug)]
pub struct AuditLog<S, C> {
    store: S,
    clock: C,
    chain_id: RequestId,
    chain: Mutex<Chain>,
    ready: AtomicBool,
}

impl<S: ObjectStore, C: Clock> AuditLog<S, C> {
    /// The audit log of a replica that starts now, writing to `store` at the instants of
    /// `clock`. Its `chain_id` is a UUID version 7 drawn from `clock` and `randomness`
    /// (AUD-3.5, ENG-4.2). Nothing is written yet, and it is not ready until its start-up
    /// record is confirmed ([`Self::start`]).
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the chain identifier cannot be drawn.
    pub fn new<R: Randomness + ?Sized>(
        store: S,
        clock: C,
        randomness: &R,
    ) -> Result<Self, AuditError> {
        let chain_id = generate_request_id(&clock, randomness).map_err(|_| AuditError::Internal)?;
        Ok(Self {
            store,
            clock,
            chain_id,
            chain: Mutex::new(Chain {
                next: Position::first(),
                started: false,
            }),
            ready: AtomicBool::new(false),
        })
    }

    /// The identifier of the chain of this replica.
    #[must_use]
    pub const fn chain_id(&self) -> &RequestId {
        &self.chain_id
    }

    /// The prefix under which every record of this chain is written.
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the prefix is not a key, which a UUID never makes.
    pub fn chain_prefix(&self) -> Result<ObjectKey, AuditError> {
        chain::chain_prefix(&self.chain_id)
    }

    /// Whether the audit log can record: the start-up record is confirmed and the last write
    /// succeeded (AUD-1.2). `/readyz` reports it.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Writes the start-up record, the first of the chain, unless the store already confirmed
    /// it (AUD-6.2, AUD-3.5).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the store does not confirm it; [`AuditError::Internal`]
    /// when the record cannot be written as canonical JSON.
    pub async fn start(&self) -> Result<(), AuditError> {
        let mut chain = self.chain.lock().await;
        self.ensure_started(&mut chain).await
    }

    /// Records `event` and returns once the store confirms it (AUD-1.1), with where the record
    /// is: what a receipt links to (RCP-2.9). The start-up record is retried first while it is
    /// not confirmed (AUD-3.5).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the store does not confirm the record or the start-up
    /// record (AUD-1.2): the event is then not recorded, and the next record takes its
    /// position. [`AuditError::Internal`] when the record cannot be written as canonical JSON.
    pub async fn record(&self, event: &AuditEvent) -> Result<RecordPosition, AuditError> {
        let body = record::body(event)?;
        let mut chain = self.chain.lock().await;
        self.ensure_started(&mut chain).await?;
        match self.write(&mut chain, body.clone()).await? {
            Written::Confirmed(position) => Ok(position),
            Written::EarlierAttempt => match self.write(&mut chain, body).await? {
                Written::Confirmed(position) => Ok(position),
                Written::EarlierAttempt => Err(self.unavailable()),
            },
        }
    }

    async fn ensure_started(&self, chain: &mut Chain) -> Result<(), AuditError> {
        if !chain.started {
            self.write(chain, record::startup()?).await?;
            chain.started = true;
        }
        Ok(())
    }

    /// Writes `body` at the current position, only if absent (AUD-1.3).
    async fn write(
        &self,
        chain: &mut Chain,
        body: Map<String, Value>,
    ) -> Result<Written, AuditError> {
        let recorded_at = self.clock.now_utc();
        let sealed = chain::seal(body, &self.chain_id, &chain.next, recorded_at)?;
        let position = RecordPosition {
            chain_id: self.chain_id.to_string(),
            seq: chain.next.seq,
            hash: sealed.hash.clone(),
            recorded_at,
        };
        let written = match self.store.create(&sealed.key, sealed.bytes).await {
            Ok(ConditionalWrite::Written(_)) => Written::Confirmed(position),
            Ok(ConditionalWrite::Rejected) => {
                let hash = self.earlier_attempt(&sealed.key, &chain.next).await?;
                chain.next = chain.next.after(hash);
                self.ready.store(true, Ordering::Release);
                return Ok(Written::EarlierAttempt);
            }
            Err(_) => return Err(self.unavailable()),
        };
        chain.next = chain.next.after(sealed.hash);
        self.ready.store(true, Ordering::Release);
        Ok(written)
    }

    /// The hash of the record already at `key`, when an earlier attempt wrote it at
    /// `position`. Anything else there is never overwritten (AUD-1.3), and the log stays
    /// unavailable.
    async fn earlier_attempt(
        &self,
        key: &ObjectKey,
        position: &Position,
    ) -> Result<String, AuditError> {
        let stored = self
            .store
            .read(key)
            .await
            .map_err(|_| self.unavailable())?
            .ok_or_else(|| self.unavailable())?;
        chain::earlier_attempt(&stored.bytes, &self.chain_id, position)
            .ok_or_else(|| self.unavailable())
    }

    /// Marks the log not ready and returns the failure of an unconfirmed write (AUD-1.2).
    fn unavailable(&self) -> AuditError {
        self.ready.store(false, Ordering::Release);
        AuditError::Unavailable
    }
}

/// The audit log as `/readyz` asks it, in the background (API-9.2): available when its
/// start-up record is confirmed, retried first if it is not (AUD-3.5), and its store gives that
/// record back. It writes nothing else.
impl<S: ObjectStore, C: Clock> ReadinessProbe for AuditLog<S, C> {
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async move {
            if self.start().await.is_err() {
                return false;
            }
            let Ok(first) = chain::record_key(&self.chain_id, Position::first().seq) else {
                return false;
            };
            matches!(self.store.read(&first).await, Ok(Some(_)))
        })
    }
}

/// The audit log as the request path writes to it (AUD-1.5).
impl<S: ObjectStore, C: Clock> AuditTrail for AuditLog<S, C> {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        Box::pin(Self::record(self, event))
    }
}
