//! The circuit breaker of one source (LIM-9.2 to LIM-9.4). It decides from what it is told: it
//! knows neither the requests that wait nor the lanes.

use std::time::Duration;

use accipiter_ports::MonotonicInstant;

use crate::CircuitSettings;

/// The circuit breaker of one source.
#[derive(Debug, Default)]
pub struct Circuit {
    /// The consecutive failures while it is closed.
    failures: u64,
    open: Option<Open>,
}

/// An open circuit breaker.
#[derive(Debug)]
struct Open {
    /// When the current interval began.
    since: MonotonicInstant,
    /// The one request let in since the interval passed, which will be the probe (LIM-9.3).
    probe: Option<u64>,
}

impl Circuit {
    /// Whether it is open.
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The seconds until the next probe at `now`, rounded up and never below 1, when it is open
    /// (LIM-9.2).
    pub fn retry_after_seconds(
        &self,
        now: MonotonicInstant,
        settings: &CircuitSettings,
    ) -> Option<u64> {
        let open = self.open.as_ref()?;
        let left = settings
            .probe_interval
            .saturating_sub(now.duration_since(open.since));
        let rounded = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        Some(rounded.max(1))
    }

    /// Whether it lets a request in at `now`: always while it is closed, and while it is open the
    /// first one since the interval passed (LIM-9.3).
    pub fn lets_in(&self, now: MonotonicInstant, settings: &CircuitSettings) -> bool {
        self.open.as_ref().is_none_or(|open| {
            let passed: Duration = now.duration_since(open.since);
            open.probe.is_none() && passed >= settings.probe_interval
        })
    }

    /// The request `number` is let in: it is the probe of an open circuit breaker.
    pub const fn let_in(&mut self, number: u64) {
        if let Some(open) = self.open.as_mut() {
            open.probe = Some(number);
        }
    }

    /// The request `number` ended and told nothing of the source: if it was the probe, the next
    /// request is (LIM-9.3).
    pub fn untold(&mut self, number: u64) {
        if let Some(open) = self.open.as_mut()
            && open.probe == Some(number)
        {
            open.probe = None;
        }
    }

    /// The source answered: the count of failures is zero again, and an open circuit breaker
    /// closes, whichever request it was. Returns whether it closed.
    pub const fn answered(&mut self) -> bool {
        self.failures = 0;
        self.open.take().is_some()
    }

    /// The source failed the request `number` at `now`. A probe begins another interval; a closed
    /// circuit breaker counts it. Returns whether it opened.
    pub fn failed(
        &mut self,
        number: u64,
        now: MonotonicInstant,
        settings: &CircuitSettings,
    ) -> bool {
        if let Some(open) = self.open.as_mut() {
            if open.probe == Some(number) {
                *open = Open {
                    since: now,
                    probe: None,
                };
            }
            return false;
        }
        self.failures += 1;
        if self.failures < settings.failures_to_open.get() {
            return false;
        }
        self.failures = 0;
        self.open = Some(Open {
            since: now,
            probe: None,
        });
        true
    }
}
