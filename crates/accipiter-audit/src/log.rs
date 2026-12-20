//! The audit log of one replica: one chain, written in groups (AUD-1, AUD-6.2, AUD-6.3).

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, AuditWait, Clock, ObjectKey, ObjectStore, PortFuture,
    Randomness, ReadinessProbe, RecordPosition, SystemWait, generate_request_id,
};

use crate::chain::{self, Position};
use crate::forward::{AuditDestination, ForwardSettings, Forwarder};
use crate::record;
use crate::settings::GroupCommit;
use crate::writer::{Reply, Writer};

/// The audit component of one replica (AUD-1.5): it alone writes the audit log, through the
/// storage interface of the durable place (AUD-1.6), and waits through `W` (AUD-6.3, AUD-6.6).
pub struct AuditLog<S, C, W = SystemWait> {
    writer: Arc<Writer<S, C, W>>,
}

impl<S: ObjectStore + 'static, C: Clock + 'static> AuditLog<S, C> {
    /// The audit log of a replica that starts now, writing to `store` at the instants of
    /// `clock`, with the default settings of group commit and the waits of [`SystemWait`]. See
    /// [`Self::with_group_commit`].
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the chain identifier cannot be drawn.
    pub fn new<R: Randomness + ?Sized>(
        store: S,
        clock: C,
        randomness: &R,
    ) -> Result<Self, AuditError> {
        Self::with_group_commit(
            store,
            clock,
            SystemWait::new(),
            randomness,
            GroupCommit::default(),
        )
    }
}

impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> AuditLog<S, C, W> {
    /// The audit log of a replica that starts now, writing to `store` at the instants of
    /// `clock`, waiting through `wait`, with the group commit of `settings`. Its `chain_id` is a
    /// UUID version 7 drawn from `clock` and `randomness` (AUD-3.5, ENG-4.2). Nothing is written
    /// yet, and it is not ready until its start-up record is confirmed ([`Self::start`]).
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the chain identifier cannot be drawn.
    pub fn with_group_commit<R: Randomness + ?Sized>(
        store: S,
        clock: C,
        wait: W,
        randomness: &R,
        settings: GroupCommit,
    ) -> Result<Self, AuditError> {
        let chain_id = generate_request_id(&clock, randomness).map_err(|_| AuditError::Internal)?;
        Ok(Self {
            writer: Arc::new(Writer::new(store, clock, wait, chain_id, settings)),
        })
    }

    /// The identifier of the chain of this replica.
    #[must_use]
    pub fn chain_id(&self) -> &RequestId {
        &self.writer.chain_id
    }

    /// The prefix under which every group of this chain is written.
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the prefix is not a key, which a UUID never makes.
    pub fn chain_prefix(&self) -> Result<ObjectKey, AuditError> {
        chain::chain_prefix(self.chain_id())
    }

    /// The forwarder of this audit log to `destination`, in batches as `settings` states
    /// (AUD-8.6 to AUD-8.9). It does nothing until it runs, on a task of its own.
    pub fn forwarder<D: AuditDestination>(
        &self,
        destination: D,
        settings: ForwardSettings,
    ) -> Forwarder<S, C, W, D> {
        Forwarder::new(Arc::clone(&self.writer), destination, settings)
    }

    /// Whether the audit log can record: the start-up record is confirmed and the last write
    /// succeeded (AUD-1.2). `/readyz` reports it.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.writer.is_ready()
    }

    /// Writes the start-up record, the first of the chain, unless the store already confirmed
    /// it (AUD-6.2, AUD-3.5). It waits at most `audit.confirm_timeout_ms` (AUD-6.6).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the store does not confirm it in time;
    /// [`AuditError::Internal`] when the record cannot be written as canonical JSON, or outside
    /// a runtime.
    pub async fn start(&self) -> Result<(), AuditError> {
        if self.writer.started() {
            return Ok(());
        }
        self.confirmed(None).await.map(|_| ())
    }

    /// Records `event` in the next group and returns once the store confirms that group
    /// (AUD-1.1, AUD-6.3), with where the record is: what a receipt links to (RCP-2.9). The
    /// start-up record is written first while it is not confirmed (AUD-3.5).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the store does not confirm the group within
    /// `audit.confirm_timeout_ms` of the moment the record joined it (AUD-1.2, AUD-6.6): no
    /// data may then leave. [`AuditError::Internal`] when the record cannot be written as
    /// canonical JSON, or outside a runtime.
    pub async fn record(&self, event: &AuditEvent) -> Result<RecordPosition, AuditError> {
        let body = record::body(event)?;
        self.confirmed(Some(body))
            .await?
            .ok_or(AuditError::Internal)
    }

    /// Joins `body` to the next group and waits for its answer (AUD-6.6).
    async fn confirmed(&self, body: Option<Map<String, Value>>) -> Reply {
        confirmed(&self.writer, body).await
    }
}

/// Joins `body` to the next group of `writer` and waits for its answer, at most
/// `audit.confirm_timeout_ms` from now (AUD-6.6). The write in flight goes on.
pub(crate) async fn confirmed<S, C, W>(
    writer: &Arc<Writer<S, C, W>>,
    body: Option<Map<String, Value>>,
) -> Reply
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    let mut receiver = writer.join(body)?;
    let mut limit = writer.wait.wait(writer.settings.confirm_timeout());
    let answer = poll_fn(|context| {
        if let Poll::Ready(answer) = Pin::new(&mut receiver).poll(context) {
            return Poll::Ready(Some(answer));
        }
        limit.as_mut().poll(context).map(|()| None)
    })
    .await;
    match answer {
        Some(Ok(reply)) => reply,
        Some(Err(_)) | None => Err(writer.unavailable()),
    }
}

impl<S, C, W> std::fmt::Debug for AuditLog<S, C, W> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuditLog")
            .field("chain_id", &self.writer.chain_id)
            .finish_non_exhaustive()
    }
}

/// The audit log as `/readyz` asks it, in the background (API-9.2): available when its
/// start-up record is confirmed, retried first if it is not (AUD-3.5), and its store gives the
/// group of that record back. It writes nothing else.
impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> ReadinessProbe
    for AuditLog<S, C, W>
{
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async move {
            if self.start().await.is_err() {
                return false;
            }
            let Ok(first) = chain::record_key(self.chain_id(), Position::first().seq) else {
                return false;
            };
            matches!(self.writer.store.read(&first).await, Ok(Some(_)))
        })
    }
}

/// The audit log as the request path writes to it (AUD-1.5).
impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> AuditTrail
    for AuditLog<S, C, W>
{
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        Box::pin(Self::record(self, event))
    }
}
