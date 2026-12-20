//! How late sealing is: the instant of the last stored seal, which the audit log reads to stop
//! recording once it is older than `audit.seal_max_delay_seconds` (AUD-7.4, AUD-1.2).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::MonotonicInstant;

/// The instant of the last stored seal and the longest delay allowed after it. Nothing is
/// watched until a sealer arms it, so a log without a sealer is never overdue.
#[derive(Debug, Default)]
pub(crate) struct SealWatch {
    watched: Mutex<Option<Watched>>,
}

/// What an armed watch holds.
#[derive(Debug, Clone, Copy)]
struct Watched {
    /// When the last seal was stored, or when the watch was armed before any.
    since: MonotonicInstant,
    /// `audit.seal_max_delay_seconds`.
    max_delay: Duration,
}

impl SealWatch {
    fn watched(&self) -> MutexGuard<'_, Option<Watched>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts watching at `now`, which counts as the last stored seal, with `max_delay`.
    pub(crate) fn arm(&self, now: MonotonicInstant, max_delay: Duration) {
        *self.watched() = Some(Watched {
            since: now,
            max_delay,
        });
    }

    /// Notes that sealing is up to date at `now`.
    pub(crate) fn stored(&self, now: MonotonicInstant) {
        if let Some(watched) = self.watched().as_mut() {
            watched.since = now;
        }
    }

    /// The time since the last stored seal at `now`; zero while nothing is watched.
    pub(crate) fn delay(&self, now: MonotonicInstant) -> Duration {
        self.watched()
            .map_or(Duration::ZERO, |watched| now.duration_since(watched.since))
    }

    /// Whether more than the longest delay has passed since the last stored seal at `now`.
    pub(crate) fn is_overdue(&self, now: MonotonicInstant) -> bool {
        self.watched()
            .is_some_and(|watched| now.duration_since(watched.since) > watched.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> MonotonicInstant {
        MonotonicInstant::from_origin(Duration::from_secs(seconds))
    }

    #[test]
    fn aud_7_4_overdue_only_past_the_longest_delay_since_the_last_seal() {
        let watch = SealWatch::default();
        assert!(!watch.is_overdue(at(100_000)));
        assert_eq!(watch.delay(at(100_000)), Duration::ZERO);
        watch.arm(at(0), Duration::from_secs(3_600));
        assert!(!watch.is_overdue(at(3_600)));
        assert!(watch.is_overdue(at(3_601)));
        assert_eq!(watch.delay(at(600)), Duration::from_secs(600));
        watch.stored(at(3_601));
        assert!(!watch.is_overdue(at(3_602)));
        assert_eq!(watch.delay(at(3_602)), Duration::from_secs(1));
    }
}
