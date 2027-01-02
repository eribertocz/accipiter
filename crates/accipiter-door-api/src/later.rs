//! Functions of later versions: `ACC_NOT_YET_AVAILABLE` naming the operation and its version
//! (RDM-4.1, RDM-4.4, API-2.11).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::RequestId;
use accipiter_http::responses::{internal, problem_of};
use axum::response::Response;
use serde_json::{Map, Value};

use crate::route::{Method, Route, Version};

/// Whether `route` is offered only by a version later than `running`.
pub(crate) fn is_later(route: Route, running: Version) -> bool {
    route.since() > running
}

/// Whether `route` creates something whose result waits in the work place, which without `[jobs]`
/// answers `ACC_JOB_NOT_ENABLED` (JOB-1.6).
pub(crate) fn needs_jobs(route: Route) -> bool {
    const CREATED: [&str; 4] = ["/v1/jobs", "/v1/exports", "/v1/pages", "/v1/batch"];
    route.method() == Method::Post && CREATED.contains(&route.path().as_str())
}

/// The answer 501 of `route` with `ACC_NOT_YET_AVAILABLE`, with the members `operation` and
/// `available_in` (API-2.11).
///
/// The code exists only before 1.0.0 (RDM-4.4): from 1.0.0 on, and for a route the running
/// version offers, there is no such answer, and a request that reaches here answers 500.
pub(crate) fn not_yet_available(route: Route, running: Version, request_id: RequestId) -> Response {
    if running.major() >= 1 || !is_later(route, running) {
        return internal();
    }
    let mut members = Map::new();
    members.insert(
        "operation".to_owned(),
        Value::String(route.operation().to_owned()),
    );
    members.insert(
        "available_in".to_owned(),
        Value::String(route.since().to_string()),
    );
    problem_of(ErrorCode::NotYetAvailable, request_id, members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::PathTemplate;
    use accipiter_core::Scope;
    use axum::http::StatusCode;

    const QUERY: Route = Route::new(
        Method::Post,
        PathTemplate::new("/v1/query"),
        "query",
        &[Scope::Query],
        Version::new(0, 3, 0),
    );

    fn request_id() -> RequestId {
        RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap()
    }

    #[test]
    fn rdm_4_4_the_code_is_emitted_only_below_1_0_0() {
        assert!(Version::running() < Version::new(1, 0, 0));
        let before = not_yet_available(QUERY, Version::new(0, 2, 0), request_id());
        assert_eq!(before.status(), StatusCode::NOT_IMPLEMENTED);
        let after = not_yet_available(QUERY, Version::new(1, 0, 0), request_id());
        assert_eq!(after.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let offered = not_yet_available(QUERY, Version::new(0, 3, 0), request_id());
        assert_eq!(offered.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
