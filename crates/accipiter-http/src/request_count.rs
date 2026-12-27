//! The request count of a door: one observation of `accipiter_requests_total` per answered
//! request, through the `tracing` facade (OPS-5.4). The program turns it into the metric; this
//! crate never names OpenTelemetry (TEC-3.4).

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorClass;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::{Identity, Lane};
use axum::response::Response;

/// The `lane` of a request that ended before its identity was known (OPS-5.4).
const NO_LANE: &str = "none";

/// The lane a request is counted in, kept in its response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountedLane(Lane);

impl CountedLane {
    /// The lane `lane`.
    #[must_use]
    pub const fn new(lane: Lane) -> Self {
        Self(lane)
    }

    /// The lane of `identity`.
    #[must_use]
    pub fn of_identity(identity: &Identity) -> Self {
        Self(identity.lane.clone())
    }

    /// Keeps this lane in `response`, unless it has one.
    pub fn mark(self, response: &mut Response) {
        response.extensions_mut().get_or_insert(self);
    }
}

/// The lane `response` is counted in.
fn lane(response: &Response) -> &str {
    let lane = response.extensions().get::<CountedLane>();
    lane.map_or(NO_LANE, |CountedLane(lane)| lane.as_str())
}

/// The outcome of `response`: `ok`, or the class of its error (OPS-5.4).
#[must_use]
pub fn outcome(response: &Response) -> String {
    response
        .extensions()
        .get::<ErrorClass>()
        .and_then(|class| serde_json::to_value(class).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "ok".to_owned())
}

/// The name of `door` in the metrics.
const fn door_name(door: Door) -> &'static str {
    match door {
        Door::Api => "api",
        Door::Mcp => "mcp",
        Door::Sql => "sql",
    }
}

/// Counts the request that `door` answered with `response`.
pub fn count(door: Door, response: &Response) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_requests_total",
        door = door_name(door),
        lane = lane(response),
        outcome = outcome(response).as_str(),
        value = 1_u64
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::responses::{bare, bare_error, internal};
    use axum::http::StatusCode;

    #[test]
    fn ops_5_4_the_lane_is_that_of_the_request_and_none_before_its_identity_is_known() {
        let mut response = bare(StatusCode::OK);
        assert_eq!(lane(&response), "none");
        CountedLane(Lane::new("emergency".to_owned())).mark(&mut response);
        CountedLane(Lane::new("screen".to_owned())).mark(&mut response);
        assert_eq!(lane(&response), "emergency", "the first one is kept");
    }

    #[test]
    fn ops_5_4_the_outcome_is_ok_or_the_class_of_the_error() {
        assert_eq!(outcome(&bare(StatusCode::OK)), "ok");
        assert_eq!(outcome(&internal()), "internal");
        assert_eq!(
            outcome(&bare_error(
                StatusCode::BAD_REQUEST,
                ErrorClass::InvalidRequest
            )),
            "invalid_request"
        );
    }
}
