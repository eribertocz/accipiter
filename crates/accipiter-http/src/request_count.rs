//! The request count of a door: one observation of `accipiter_requests_total` per request, when
//! its answer ends, through the `tracing` facade (OPS-5.4). The program turns it into the metric;
//! this crate never names OpenTelemetry (TEC-3.4).

use std::sync::{Mutex, MutexGuard, PoisonError};

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorClass;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::Lane;
use axum::response::Response;

use crate::answer_stream::StreamEnd;

/// The `lane` of a request that ended before its identity was known (OPS-5.4).
const NO_LANE: &str = "none";

/// The `outcome` of an answer without an error (OPS-5.4).
const OK: &str = "ok";

/// The count of one request, made once, when this is dropped: with the outcome of its answer, or
/// `cancelled` when none was told, because the client went away before its end. A request whose
/// body never arrived is not processed (API-2.12), and is not counted.
#[derive(Debug)]
pub struct RequestCount {
    door: Door,
    known: Mutex<Known>,
}

/// What is known of a request so far.
#[derive(Debug, Default)]
struct Known {
    processed: bool,
    lane: Option<Lane>,
    outcome: Option<String>,
}

impl RequestCount {
    /// The count of a request that `door` receives.
    #[must_use]
    pub fn new(door: Door) -> Self {
        Self {
            door,
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The request arrived whole: it is counted from here on, whatever becomes of it.
    pub fn processed(&self) {
        self.known().processed = true;
    }

    /// Counts the request in `lane`.
    pub fn in_lane(&self, lane: Lane) {
        self.known().lane = Some(lane);
    }

    /// Counts the request with the outcome of `response`, when it ends: now, or at the end of
    /// its stream if it streams.
    pub fn answered(self, response: &mut Response) {
        match response.extensions_mut().remove::<StreamEnd>() {
            Some(end) => end.count(self),
            None => self.ended(response.extensions().get::<ErrorClass>().copied()),
        }
    }

    /// The answer ended: well, or with an error of `class`. The first end told counts.
    pub(crate) fn ended(&self, class: Option<ErrorClass>) {
        let mut known = self.known();
        known.outcome.get_or_insert_with(|| outcome(class));
    }
}

impl Drop for RequestCount {
    fn drop(&mut self) {
        let door = door_name(self.door);
        let known = self.known.get_mut().unwrap_or_else(PoisonError::into_inner);
        let outcome = match known.outcome.take() {
            Some(outcome) => outcome,
            None if known.processed => outcome(Some(ErrorClass::Cancelled)),
            None => return,
        };
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_requests_total",
            door = door,
            lane = known.lane.as_ref().map_or(NO_LANE, Lane::as_str),
            outcome = outcome.as_str(),
            value = 1_u64
        );
    }
}

/// The outcome of an answer: `ok`, or the class of its error (OPS-5.4).
fn outcome(class: Option<ErrorClass>) -> String {
    class
        .and_then(|class| serde_json::to_value(class).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| OK.to_owned())
}

/// The name of `door` in the metrics.
pub(crate) const fn door_name(door: Door) -> &'static str {
    match door {
        Door::Api => "api",
        Door::Mcp => "mcp",
        Door::Sql => "sql",
    }
}

#[cfg(test)]
mod tests;
