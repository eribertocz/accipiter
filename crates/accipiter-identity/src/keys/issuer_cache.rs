//! What the key source keeps of one issuer between requests, and how a request decides whether
//! it needs an exchange with the issuer (IDN-4.1 to IDN-4.3, IDN-4.6).

use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{IssuerId, MonotonicInstant};
use tokio::sync::Notify;

use super::discovery::KeyLocation;
use super::freshness::{MAXIMUM_AGE, REFRESH_ATTEMPT_INTERVAL};
use super::{KeySet, KeysUnavailable};
use crate::algorithm::Algorithm;

/// Keys received from an issuer.
#[derive(Debug)]
pub(super) struct StoredKeys {
    pub(super) keys: Arc<KeySet>,
    pub(super) fetched_at: MonotonicInstant,
    pub(super) freshness: Duration,
}

/// What is kept of one issuer between requests.
#[derive(Debug, Default)]
pub(super) struct CachedKeys {
    pub(super) stored: Option<StoredKeys>,
    last_attempt: Option<MonotonicInstant>,
    /// Whether a refresh is in progress: the requests that need one wait for it instead of
    /// starting another (IDN-4.6).
    refreshing: bool,
}

/// Which keys a request asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Need {
    /// The current keys: fresh ones are used at once (IDN-4.1).
    Current,
    /// Keys after a token named a `kid` the stored keys do not hold (IDN-4.3).
    AfterUnknownKey,
}

/// What a request does to obtain the keys of an issuer.
#[derive(Debug)]
pub(super) enum Step {
    /// The keys, or their absence, are known without an exchange.
    Ready(Result<Arc<KeySet>, KeysUnavailable>),
    /// A refresh is in progress: wait for it, then use what it left (IDN-4.6).
    WaitForRefresh,
    /// Start the refresh at this instant, as its one exchange; the refresh is already marked as
    /// in progress.
    Refresh(MonotonicInstant),
}

impl CachedKeys {
    /// The stored keys, while they are fresh (IDN-4.1).
    fn fresh(&self, now: MonotonicInstant) -> Option<Arc<KeySet>> {
        self.stored
            .as_ref()
            .filter(|stored| now.duration_since(stored.fetched_at) < stored.freshness)
            .map(|stored| Arc::clone(&stored.keys))
    }

    /// The stored keys, while they are within the maximum age (IDN-4.2).
    pub(super) fn usable(&self, now: MonotonicInstant) -> Result<Arc<KeySet>, KeysUnavailable> {
        self.stored
            .as_ref()
            .filter(|stored| now.duration_since(stored.fetched_at) <= MAXIMUM_AGE)
            .map(|stored| Arc::clone(&stored.keys))
            .ok_or(KeysUnavailable)
    }

    /// Whether a refresh may be attempted now: at most once every 30 seconds per issuer, after a
    /// failed refresh (IDN-4.2) and for an unknown `kid` (IDN-4.3).
    fn may_attempt_refresh(&self, now: MonotonicInstant) -> bool {
        self.last_attempt
            .is_none_or(|last| now.duration_since(last) >= REFRESH_ATTEMPT_INTERVAL)
    }

    /// What a request that needs `need` at `now` does. When it is to refresh, the refresh is
    /// marked as in progress here, under the lock, so that no other request starts another.
    pub(super) fn step(&mut self, need: Need, now: MonotonicInstant) -> Step {
        if need == Need::Current
            && let Some(fresh) = self.fresh(now)
        {
            return Step::Ready(Ok(fresh));
        }
        if self.refreshing {
            return Step::WaitForRefresh;
        }
        if self.may_attempt_refresh(now) {
            self.last_attempt = Some(now);
            self.refreshing = true;
            return Step::Refresh(now);
        }
        Step::Ready(self.usable(now))
    }
}

/// One trusted issuer, as the key source sees it.
#[derive(Debug)]
pub(super) struct IssuerKeys {
    pub(super) id: IssuerId,
    pub(super) location: KeyLocation,
    pub(super) algorithms: BTreeSet<Algorithm>,
    cache: Mutex<CachedKeys>,
    /// Wakes the threads that wait for a refresh to end.
    refresh_ended: Condvar,
    /// Wakes the tasks that await a refresh to end, without holding a thread (IDN-4.6).
    refresh_ended_for_tasks: Notify,
}

impl IssuerKeys {
    /// An issuer with no keys yet.
    pub(super) fn new(
        id: IssuerId,
        location: KeyLocation,
        algorithms: BTreeSet<Algorithm>,
    ) -> Self {
        Self {
            id,
            location,
            algorithms,
            cache: Mutex::new(CachedKeys::default()),
            refresh_ended: Condvar::new(),
            refresh_ended_for_tasks: Notify::new(),
        }
    }

    /// The cache, locked. It is never held during an exchange with the issuer (IDN-4.6).
    pub(super) fn lock(&self) -> MutexGuard<'_, CachedKeys> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks the calling thread until the refresh in progress ends, and returns the keys it
    /// left at `now`: for a caller that serves no other request.
    pub(super) fn after_refresh_blocking(
        &self,
        cached: MutexGuard<'_, CachedKeys>,
        now: impl FnOnce() -> MonotonicInstant,
    ) -> Result<Arc<KeySet>, KeysUnavailable> {
        let cached = self
            .refresh_ended
            .wait_while(cached, |cached| cached.refreshing)
            .unwrap_or_else(PoisonError::into_inner);
        cached.usable(now())
    }

    /// The notification of the end of the refresh in progress. It must be created while the
    /// cache is locked, so that the end of the refresh cannot come before it.
    pub(super) fn refresh_end(&self) -> tokio::sync::futures::Notified<'_> {
        self.refresh_ended_for_tasks.notified()
    }
}

/// A refresh in progress. However it ends, even without its exchange ever running, dropping it
/// marks the refresh as ended and wakes the requests that wait for it.
pub(super) struct RefreshInProgress(pub(super) Arc<IssuerKeys>);

impl Drop for RefreshInProgress {
    fn drop(&mut self) {
        self.0.lock().refreshing = false;
        self.0.refresh_ended.notify_all();
        self.0.refresh_ended_for_tasks.notify_waiters();
    }
}
