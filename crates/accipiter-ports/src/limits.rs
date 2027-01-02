//! The interface of the limits component: per user, per lane, per query and per source (LIM-1,
//! LIM-4, LIM-5, LIM-6, LIM-9).
//!
//! Limits protect the service; they are not access control (LIM-1.4). Nothing here takes the
//! roles, the attributes or the scopes of an identity: a user is only the pair (`issuer_id`,
//! `subject`), counted per lane (LIM-4.1).

mod execution;
mod monitor;
mod rejection;
mod slot;
mod standing;
mod turn;
mod user;

use std::collections::BTreeSet;

pub use execution::{ByteSize, ExecutionLimits, PlanLimits, ResultByteCount};
pub use monitor::{
    CircuitChange, CircuitStatus, LaneStatus, LimitsMonitor, LimitsReading, LimitsStatus,
    MemoryBudget,
};
pub use rejection::{CONCURRENCY_RETRY_AFTER_SECONDS, LimitRejection};
pub use slot::ConcurrencySlot;
pub use standing::{Consumption, UserLimits, UserStanding};
pub use turn::{AskedTurn, ExecutionTurn, QueuedTurn, SourceAnswer};
pub use user::LimitedUser;

/// The limits of the requests of every user.
///
/// Each method decides at once (LIM-1.3); none waits. The order in which the request path asks
/// them is the request path's: at stage 3 the requests per minute, then the simultaneous requests,
/// then the daily quota (LIM-3.1); at stage 7 the turn of the query (LIM-3.2). An operator reads
/// their state ([`LimitsReading`], LIM-11.4).
pub trait RequestLimits: LimitsReading {
    /// Admits one more request of `user` within the requests per minute of its lane, and counts
    /// it (LIM-4.2). A rejected request is not counted.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Rate`] with the seconds until the oldest counted request leaves the
    /// window.
    fn admit_rate(&self, user: &LimitedUser) -> Result<(), LimitRejection>;

    /// Counts `lists` more requests of `user` beside the one that [`Self::admit_rate`] just
    /// admitted: the lists of a search by value, all in one step (DIS-9.1a).
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Rate`] when they do not all fit, with the seconds until they do. None
    /// is counted then, nor the one admitted before.
    fn admit_lists(&self, user: &LimitedUser, lists: usize) -> Result<(), LimitRejection>;

    /// Takes one of the simultaneous requests of `user` in its lane, queued or executing, until
    /// the returned slot is dropped (LIM-4.3).
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Concurrency`] when every slot of the user is taken. The request, which
    /// [`Self::admit_rate`] just counted, then counts no more (LIM-3.1).
    fn admit_concurrent(&self, user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection>;

    /// Takes one of the simultaneous requests of `user` as [`Self::admit_concurrent`], if one is
    /// free, for a request that waits for it and was counted when it came: nothing is counted nor
    /// taken back (API-5.1a).
    fn free_slot(&self, user: &LimitedUser) -> Option<ConcurrencySlot>;

    /// Lets a request of `user` go on while what ended today is below the daily quota, if the user
    /// has one in the lane (LIM-4.4, LIM-4.4a).
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Quota`] with the seconds until the quota resets. The request, which
    /// [`Self::admit_rate`] just counted, then counts no more (LIM-3.1).
    fn admit_quota(&self, user: &LimitedUser) -> Result<(), LimitRejection>;

    /// The limits of `user` in its lane and what the user consumes of them, for a request that
    /// this replica just admitted and that is not counted (LIM-11.1).
    fn standing(&self, user: &LimitedUser) -> UserStanding;

    /// The limits of one execution in `user`'s lane of a plan that declares `plan` (LIM-1.1,
    /// LIM-1.2, LIM-6.1, LIM-6.3). No request can raise them.
    fn execution_limits(&self, user: &LimitedUser, plan: PlanLimits) -> ExecutionLimits;

    /// Asks for the turn of a query of `user`, whose plan reads `sources`, in the worker processes
    /// of its lane (LIM-3.2, LIM-5, LIM-9.1a).
    ///
    /// # Errors
    ///
    /// [`LimitRejection::SourceCircuitOpen`] when the circuit breaker of one of `sources` is open
    /// and lets no request in now (LIM-9.2, LIM-9.3); otherwise [`LimitRejection::QueueFull`] when
    /// the query cannot run at once and the queue of the lane is full (LIM-5.1).
    fn ask_turn(
        &self,
        user: &LimitedUser,
        sources: &BTreeSet<String>,
    ) -> Result<AskedTurn, LimitRejection>;
}
