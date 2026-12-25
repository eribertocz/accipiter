//! The daily quota: the seconds of execution of each user and lane, counted by each replica and
//! shared through the work place (LIM-4.4, LIM-4.4a).
//!
//! A request only reads and adds in memory ([`DailyQuota`]). The program writes what this replica
//! counted and reads what the others did in the background ([`QuotaSharing`]), so a work place that
//! does not answer leaves each replica with its local count and nothing else (LIM-4.5). A user is
//! only its owner digest, here and in the objects (OPS-2.14).

mod day;
mod ledger;
mod objects;
mod sharing;

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{Clock, LimitRejection, LimitedUser, OwnerDigests, UtcDay};

use day::BusinessDays;
use ledger::Ledger;
pub use sharing::QuotaSharing;

/// Where a warning goes that whoever operates has to read (OPS-5.3). It never names a user.
pub type TechnicalLog = Arc<dyn Fn(&str) + Send + Sync>;

/// The seconds of execution of each user and lane today, in every replica: those of this one at
/// once, and those of the others as last read (LIM-4.4a).
pub struct DailyQuota {
    days: BusinessDays,
    clock: Arc<dyn Clock>,
    digests: Arc<dyn OwnerDigests>,
    ledger: Mutex<Ledger>,
    log: TechnicalLog,
}

impl DailyQuota {
    /// The quotas of the days of `time_zone`, the business time zone, told by `clock` (ENG-4.2).
    /// `digests` stands for each user, and `log` takes the warnings.
    #[must_use]
    pub fn new(
        time_zone: &str,
        digests: Arc<dyn OwnerDigests>,
        clock: Arc<dyn Clock>,
        log: TechnicalLog,
    ) -> Self {
        Self {
            days: BusinessDays::of(time_zone, &log),
            clock,
            digests,
            ledger: Mutex::default(),
            log,
        }
    }

    /// Lets a request of `user` go on while what ended today is below `quota` seconds.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Quota`] with the seconds until the next midnight, rounded up.
    pub(crate) fn admit(
        &self,
        user: &LimitedUser,
        quota: NonZeroU64,
    ) -> Result<(), LimitRejection> {
        if self.used(user) < Duration::from_secs(quota.get()) {
            return Ok(());
        }
        Err(LimitRejection::Quota {
            retry_after_seconds: self.days.seconds_left(self.clock.now_utc()),
        })
    }

    /// The time of the executions of `user` in its lane that ended today, in every replica.
    pub(crate) fn used(&self, user: &LimitedUser) -> Duration {
        let digest = self.digest(user);
        let today = self.today();
        self.ledger().total(today, user.lane().as_str(), &digest)
    }

    /// Adds `spent`, the time of an execution of `user` that ends now.
    pub(crate) fn add(&self, user: &LimitedUser, spent: Duration) {
        let digest = self.digest(user);
        let today = self.today();
        self.ledger()
            .add(today, user.lane().as_str(), digest, spent);
    }

    /// Tells the technical log `warning`.
    pub(crate) fn tell(&self, warning: &str) {
        (self.log)(warning);
    }

    fn digest(&self, user: &LimitedUser) -> String {
        self.digests.owner_digest(user.issuer_id(), user.subject())
    }

    /// The day of the business time zone now.
    fn today(&self) -> UtcDay {
        self.days.day_of(self.clock.now_utc())
    }

    /// The ledger, locked: never while the store is waited for.
    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
