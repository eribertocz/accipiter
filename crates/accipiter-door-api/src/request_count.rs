//! The request count of the door: one observation of `accipiter_requests_total` per answered
//! request, through the `tracing` facade (OPS-5.4). The program turns it into the metric; this
//! crate never names OpenTelemetry (TEC-3.4).

use accipiter_contracts::documents::error::ErrorClass;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::{Identity, Lane};
use axum::response::Response;

/// The `lane` of a request that ended before its identity was known (OPS-5.4).
const NO_LANE: &str = "none";

/// The lane of the operation and administration functions (LIM-2.7).
const EMERGENCY: &str = "emergency";

/// The prefix of the paths of the administration functions (LIM-2.7).
const ADMINISTRATION: &str = "/v1/admin/";

/// Whether `path` is that of an administration function (LIM-2.7).
pub(crate) fn is_administration(path: &str) -> bool {
    path.starts_with(ADMINISTRATION)
}

/// The lane a request is counted in, kept in its response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CountedLane(Lane);

impl CountedLane {
    /// The lane `emergency`.
    pub(crate) fn emergency() -> Self {
        Self(Lane::new(EMERGENCY.to_owned()))
    }

    /// The lane of a request of `identity` to `path` that passed its checks: `emergency` for an
    /// administration function, whose scope it holds, and the lane of its identity otherwise
    /// (LIM-2.2, LIM-2.7).
    pub(crate) fn of(identity: &Identity, path: &str) -> Self {
        if is_administration(path) {
            Self::emergency()
        } else {
            Self::of_identity(identity)
        }
    }

    /// The lane of `identity`.
    pub(crate) fn of_identity(identity: &Identity) -> Self {
        Self(identity.lane.clone())
    }

    /// Keeps this lane in `response`, unless it has one.
    pub(crate) fn mark(self, response: &mut Response) {
        response.extensions_mut().get_or_insert(self);
    }
}

/// The lane `response` is counted in.
fn lane(response: &Response) -> &str {
    let lane = response.extensions().get::<CountedLane>();
    lane.map_or(NO_LANE, |CountedLane(lane)| lane.as_str())
}

/// The outcome of `response`: `ok`, or the class of its error (OPS-5.4).
pub(crate) fn outcome(response: &Response) -> String {
    response
        .extensions()
        .get::<ErrorClass>()
        .and_then(|class| serde_json::to_value(class).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "ok".to_owned())
}

/// Counts the request answered with `response`.
pub(crate) fn count(response: &Response) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_requests_total",
        door = "api",
        lane = lane(response),
        outcome = outcome(response).as_str(),
        value = 1_u64
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_http::responses::{bare, bare_error, internal};
    use axum::http::StatusCode;

    #[test]
    fn ops_5_4_the_lane_is_that_of_the_request_and_none_before_its_identity_is_known() {
        let mut response = bare(StatusCode::OK);
        assert_eq!(lane(&response), "none");
        CountedLane::emergency().mark(&mut response);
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
