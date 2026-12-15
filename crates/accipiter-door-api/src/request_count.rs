//! The request count of the door: one observation of `accipiter_requests_total` per answered
//! request, through the `tracing` facade (OPS-5.4). The program turns it into the metric; this
//! crate never names OpenTelemetry (TEC-3.4).

use accipiter_contracts::documents::error::ErrorClass;
use accipiter_contracts::telemetry::METRIC_TARGET;
use axum::response::Response;

/// The `lane` of a request that runs in no lane. In this version no request of the door runs
/// in a lane (LIM-11).
const NO_LANE: &str = "none";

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
        lane = NO_LANE,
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
