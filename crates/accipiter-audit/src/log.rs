//! The audit log of one replica: one chain, written in groups (AUD-1, AUD-6.2, AUD-6.3).

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, AuditWait, Clock, GroupedRejection, ObjectKey, ObjectStore,
    PortFuture, ReadinessProbe, RecordPosition, Status, SystemAction, SystemEvent, SystemWait,
    generate_request_id,
};

use crate::chain::{self, Position};
use crate::floods;
use crate::follow::SealFollower;
use crate::forward::{AuditDestination, ForwardSettings, Forwarder};
use crate::group::Body;
use crate::record;
use crate::seal::SealWatch;
use crate::sealing::Sealing;
use crate::settings::GroupCommit;
use crate::timestamp::TimestampAuthority;
use crate::writer::{Joining, Reply, Writer};

/// The audit component of one replica (AUD-1.5): it alone writes the audit log, through the
/// storage interface of the durable place (AUD-1.6), and waits through `W` (AUD-6.3, AUD-6.6).
pub struct AuditLog<S, C, W = SystemWait> {
    pub(crate) writer: Arc<Writer<S, C, W>>,
    /// How late sealing is, once a sealer watches this log (AUD-7.4).
    pub(crate) sealing: SealWatch,
}

impl<S: ObjectStore + 'static, C: Clock + 'static> AuditLog<S, C> {
    /// The audit log of a replica that starts now, writing to `store` at the instants of
    /// `clock` and sealing with `sealing`, with the default settings of group commit and the
    /// waits of [`SystemWait`]. See [`Self::with_group_commit`].
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the chain identifier cannot be drawn.
    pub fn new(store: S, clock: C, sealing: Sealing) -> Result<Self, AuditError> {
        Self::with_group_commit(
            store,
            clock,
            SystemWait::new(),
            sealing,
            GroupCommit::default(),
        )
    }
}

impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> AuditLog<S, C, W> {
    /// The audit log of a replica that starts now, writing to `store` at the instants of
    /// `clock`, waiting through `wait`, with the group commit of `settings`, sealing with
    /// `sealing` (AUD-5). Its `chain_id` is a UUID version 7 drawn from `clock` and the
    /// randomness of `sealing` (AUD-3.5, ENG-4.2). Nothing is written yet, and it is not ready
    /// until its start-up record is confirmed ([`Self::start`]).
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] when the chain identifier cannot be drawn.
    pub fn with_group_commit(
        store: S,
        clock: C,
        wait: W,
        sealing: Sealing,
        settings: GroupCommit,
    ) -> Result<Self, AuditError> {
        let chain_id = generate_request_id(&clock, sealing.randomness.as_ref())
            .map_err(|_| AuditError::Internal)?;
        Ok(Self {
            writer: Arc::new(Writer::new(store, clock, wait, chain_id, settings, sealing)),
            sealing: SealWatch::default(),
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

    /// The follower of the seals stored in `seals`: the time stamps of `authorities`, each
    /// request with a nonce drawn from `randomness`, and the copy to `copy` (AUD-7.5, AUD-7.8,
    /// OPS-2.12). Its alarms are recorded in this log. It does nothing until it runs.
    pub fn seal_follower<P: ObjectStore, Q: ObjectStore>(
        &self,
        seals: P,
        copy: Option<Q>,
        authorities: Vec<TimestampAuthority>,
        randomness: Arc<dyn accipiter_ports::Randomness>,
    ) -> SealFollower<S, C, W, P, Q> {
        SealFollower::new(
            Arc::clone(&self.writer),
            seals,
            copy,
            authorities,
            randomness,
        )
    }

    /// Whether the audit log can record: the start-up record is confirmed, the last write
    /// succeeded, and sealing is not later than `audit.seal_max_delay_seconds` (AUD-1.2,
    /// AUD-7.4). `/readyz` reports it.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.writer.is_ready() && !self.seal_overdue()
    }

    /// Whether the last stored seal is older than `audit.seal_max_delay_seconds` (AUD-7.4).
    fn seal_overdue(&self) -> bool {
        self.sealing.is_overdue(self.writer.clock.now_monotonic())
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
        self.confirmed(None, Joining::Open).await.map(|_| ())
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
    /// canonical JSON, or outside a runtime. [`AuditError::Unavailable`] too while sealing is
    /// later than `audit.seal_max_delay_seconds` (AUD-7.4), and once the chain is closed
    /// (AUD-6.4).
    pub async fn record(&self, event: &AuditEvent) -> Result<RecordPosition, AuditError> {
        if self.seal_overdue() {
            return Err(AuditError::Unavailable);
        }
        let body = Body {
            fields: record::body(event)?,
            sealed: record::sealed(event),
        };
        self.confirmed(Some(body), Joining::Open)
            .await?
            .ok_or(AuditError::Internal)
    }

    /// Counts `rejection` in the record of its origin, code and UTC minute, written once that
    /// minute ends (AUD-2.3).
    pub fn count_rejection(&self, rejection: &GroupedRejection) {
        floods::count(&self.writer, rejection);
    }

    /// Closes the chain with its final record, the `system` record `shutdown`, on an orderly
    /// shutdown (AUD-6.4). No record is accepted after it, and it is written however late
    /// sealing is: it serves no data.
    ///
    /// # Errors
    ///
    /// As [`Self::record`], when the store does not confirm it or the chain is already closed.
    pub async fn close(&self) -> Result<RecordPosition, AuditError> {
        floods::write_all(&self.writer).await;
        let body = Body::clear(record::body(&AuditEvent::System(SystemEvent {
            action: SystemAction::Shutdown,
            status: Status::Ok,
        }))?);
        self.confirmed(Some(body), Joining::Final)
            .await?
            .ok_or(AuditError::Internal)
    }

    /// Joins `body` to the next group and waits for its answer (AUD-6.6).
    async fn confirmed(&self, body: Option<Body>, joining: Joining) -> Reply {
        confirmed(&self.writer, body, joining).await
    }
}

/// Joins `body` to the next group of `writer` as `joining` states and waits for its answer, at
/// most `audit.confirm_timeout_ms` from now (AUD-6.6). The write in flight goes on.
pub(crate) async fn confirmed<S, C, W>(
    writer: &Arc<Writer<S, C, W>>,
    body: Option<Body>,
    joining: Joining,
) -> Reply
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
{
    let mut receiver = writer.join(body, joining)?;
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
/// start-up record is confirmed, retried first if it is not (AUD-3.5), its store gives the
/// group of that record back, and sealing is not too late (AUD-7.4). It writes nothing else.
impl<S: ObjectStore + 'static, C: Clock + 'static, W: AuditWait + 'static> ReadinessProbe
    for AuditLog<S, C, W>
{
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async move {
            if self.seal_overdue() || self.start().await.is_err() {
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

    fn count_rejection<'a>(&'a self, rejection: &'a GroupedRejection) -> PortFuture<'a, ()> {
        Self::count_rejection(self, rejection);
        Box::pin(std::future::ready(()))
    }
}
