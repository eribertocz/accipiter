//! Functions of later versions: the token, the checks in their order, the scopes, then 501
//! (API-2.11, RDM-4.1, RDM-4.3, RDM-4.4). The functions the door serves (query, request status,
//! receipt, description, the session routes and the session summary, the administration of the
//! model registry and of the result cache, the reads of the audit log, the verification of a
//! receipt, its detailed levels and the comparison, the discover functions, the status of the
//! replica, and the jobs) answer whatever
//! the version of the workspace says.

#![cfg(test)]

mod common;

use std::collections::BTreeMap;

use accipiter_door_api::route::Version;
use accipiter_door_api::routes::ROUTES;
use axum::http::StatusCode;
use common::*;

/// The operations the door serves.
const SERVED: [&str; 49] = [
    "searchValues",
    "query",
    "openSession",
    "describeSession",
    "sessionNews",
    "renewSession",
    "closeSession",
    "sessionSummary",
    "getRequest",
    "cancelRequest",
    "getReceipt",
    "getOpenApi",
    "adminListModels",
    "adminRegisterModel",
    "adminProposeModel",
    "adminApproveModel",
    "adminActivateModel",
    "adminCache",
    "adminPurgeCache",
    "adminStatus",
    "searchAudit",
    "myQueries",
    "verifyAudit",
    "usage",
    "verifyReceipt",
    "getFullReceipt",
    "getTechnicalReceipt",
    "compareReceipts",
    "getCatalog",
    "getCatalogElement",
    "searchCatalog",
    "combinable",
    "catalogChanges",
    "fieldValues",
    "freshness",
    "capabilities",
    "explain",
    "createJob",
    "listJobs",
    "getJob",
    "cancelJob",
    "getJobResult",
    "createExport",
    "getExport",
    "downloadExport",
    "createPages",
    "getPage",
    "createBatch",
    "getBatchResult",
];

#[test]
fn api_2_11_scopes_are_checked_first_then_501_names_the_operation() {
    let door = Harness::start(Mode::Direct);
    let none = bearer(NO_SCOPE_TOKEN);
    let refused = door.get("/v1/admin/requests", &[("authorization", &none)]);
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    let all = bearer(ALL_TOKEN);
    let reply = door.get("/v1/admin/requests", &[("authorization", &all)]);
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_NOT_YET_AVAILABLE");
    assert_eq!(problem["class"], "not_implemented");
    assert_eq!(problem["operation"], "adminRequests");
    assert_eq!(problem["available_in"], "0.12.0");
}

#[test]
fn api_2_11_every_later_route_answers_501_with_every_scope() {
    let (door, _, _) = Harness::start_with_jobs(&JOBS, accipiter_door_api::DEFAULT_HELD_BYTES);
    let all = bearer(ALL_TOKEN);
    let running = Version::running();
    let later = ROUTES
        .iter()
        .filter(|route| route.since() > running && !SERVED.contains(&route.operation()));
    for route in later {
        let path = route
            .path()
            .as_str()
            .replace("{id}", "abc")
            .replace("{n}", "1");
        let path = path.replace("{version}", "3").replace("{use}", "receipt");
        let method = route.method().http_name();
        let reply = door.send(request(method, &path, &[("authorization", &all)], ""));
        assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED, "{method} {path}");
        assert_eq!(reply.problem()["operation"], route.operation());
        assert_eq!(reply.problem()["available_in"], route.since().to_string());
    }
}

#[test]
fn rdm_4_1_no_function_of_the_running_version_answers_that_it_is_not_available_yet() {
    let door = Harness::start(Mode::Direct);
    let all = bearer(ALL_TOKEN);
    let headers = [
        ("authorization", all.as_str()),
        ("content-type", "application/json"),
    ];
    let running = Version::running();
    for route in ROUTES.iter().filter(|route| route.since() <= running) {
        let path = route.path().as_str().replace("{id}", "abc");
        let path = path.replace("{version}", "3");
        let method = route.method().http_name();
        let reply = door.send(request(method, &path, &headers, ""));
        assert_ne!(reply.status, StatusCode::NOT_IMPLEMENTED, "{method} {path}");
    }
}

/// The version of RDM-2 that brings each function after 0.9.0.
const LATER: [(&str, &[&str]); 2] = [
    (
        "0.11.0",
        &[
            "checkQuery",
            "createBatch",
            "getBatchResult",
            "createJob",
            "listJobs",
            "getJob",
            "cancelJob",
            "getJobResult",
            "createExport",
            "getExport",
            "downloadExport",
            "createPages",
            "getPage",
        ],
    ),
    (
        "0.12.0",
        &[
            "adminRequests",
            "adminCancelRequest",
            "adminAlarms",
            "adminAcknowledgeAlarm",
            "adminReloadConfig",
            "adminRehearseModel",
            "adminWithdrawModel",
            "adminRollbackModel",
            "adminPublications",
            "adminGetWarmPlan",
            "adminPutWarmPlan",
            "adminRotateKey",
            "adminRevokeKey",
            "adminDrain",
            "adminRepeat",
        ],
    ),
];

#[test]
fn rdm_4_1_each_later_function_names_the_version_of_the_roadmap_that_brings_it() {
    let expected: BTreeMap<&str, String> = LATER
        .iter()
        .flat_map(|(version, operations)| {
            operations
                .iter()
                .map(|operation| (*operation, (*version).to_owned()))
        })
        .collect();
    let stated: BTreeMap<&str, String> = ROUTES
        .iter()
        .filter(|route| route.since() > Version::new(0, 9, 0))
        .map(|route| (route.operation(), route.since().to_string()))
        .collect();
    assert_eq!(stated, expected);
}

#[test]
fn api_2_11_the_checks_run_in_their_order() {
    let door = Harness::start(Mode::Direct);
    let none = bearer(NO_SCOPE_TOKEN);
    let typed = [
        ("authorization", none.as_str()),
        ("content-type", "text/plain"),
    ];
    let reply = door.send(request("POST", "/v1/query?x=1", &typed, "x"));
    assert_eq!(reply.code(), "ACC_API_UNSUPPORTED_MEDIA_TYPE");
    let json = [
        ("authorization", none.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query?x=1", &json, "{}"));
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
    let reply = door.send(request("POST", "/v1/query", &json, "{}"));
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    let untyped = [("content-type", "text/plain")];
    let reply = door.send(request("POST", "/v1/query?x=1", &untyped, "x"));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
}

#[test]
fn api_2_11_a_route_with_no_scope_needs_only_a_valid_token() {
    let door = Harness::start(Mode::Direct);
    let none = bearer(NO_SCOPE_TOKEN);
    let reply = door.get("/v1/capabilities", &[("authorization", &none)]);
    assert_eq!(reply.status, StatusCode::OK);
    let reply = door.get("/v1/capabilities", &[]);
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn api_2_11_a_function_without_scopes_skips_no_step() {
    let door = Harness::start(Mode::Direct);
    let reply = door.send(request("GET", "/v1/capabilities", &[], "x"));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
    let none = bearer(NO_SCOPE_TOKEN);
    let typed = [
        ("authorization", none.as_str()),
        ("content-type", "text/plain"),
    ];
    let reply = door.send(request("GET", "/v1/capabilities", &typed, "x"));
    assert_eq!(reply.code(), "ACC_API_UNSUPPORTED_MEDIA_TYPE");
    let plain = [("authorization", none.as_str())];
    let reply = door.send(request("GET", "/v1/capabilities?x=1", &plain, ""));
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
    let reply = door.send(request("GET", "/v1/capabilities", &plain, ""));
    assert_eq!(reply.status, StatusCode::OK);
}

#[test]
fn rdm_4_3_a_later_function_is_delivered_only_as_its_minimal_form() {
    let door = Harness::start(Mode::Direct);
    let all = bearer(ALL_TOKEN);
    let headers = [
        ("authorization", all.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request(
        "POST",
        "/v1/query/check",
        &headers,
        r#"{"question":"x"}"#,
    ));
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
    let problem = reply.problem();
    let mut members: Vec<&str> = problem
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    members.sort_unstable();
    assert_eq!(
        members,
        [
            "available_in",
            "class",
            "code",
            "contract",
            "contract_version",
            "message",
            "operation",
            "request_id",
            "source",
            "status",
            "title",
            "type",
        ]
    );
}

#[test]
fn rdm_4_4_the_version_is_below_1_0_0_whenever_the_code_is_emitted() {
    let running = Version::running();
    assert!(running < Version::new(1, 0, 0));
    let door = Harness::start(Mode::Direct);
    let reply = door.send(request(
        "POST",
        "/v1/query/check",
        &[("authorization", &bearer(ALL_TOKEN))],
        "",
    ));
    assert_eq!(reply.code(), "ACC_NOT_YET_AVAILABLE");
    assert!(Version::running().major() < 1);
}

/// The request and the status of the last end record of the core's audit log.
fn last_end(door: &Harness) -> (String, accipiter_core::interfaces::Status) {
    use accipiter_core::interfaces::{AuditEvent, Status};
    door.data
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::RequestEnd(end) => Some((end.context.request_id.to_string(), end.status)),
            AuditEvent::Rejection { context, code } => Some((
                context.request_id.to_string(),
                Status::Error { code: code.into() },
            )),
            _ => None,
        })
        .next_back()
        .unwrap()
}

const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"metrics": ["sales.n"]}, "result_format": "json"}"#;

#[test]
fn api_1_1_the_door_only_translates_the_answers_of_the_core() {
    use std::sync::atomic::Ordering;

    let door = Harness::start(Mode::Direct);
    let query = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", query.as_str()),
        ("content-type", "application/json"),
    ];
    for round in 1..=2 {
        let reply = door.send(request("POST", "/v1/query", &headers, QUESTION));
        assert_eq!(reply.status, StatusCode::OK);
        let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(document["rows"], serde_json::json!([[1], [2], [3]]));
        let (request_id, status) = last_end(&door);
        assert_eq!(document["request_id"], request_id.as_str());
        assert_eq!(status, accipiter_core::interfaces::Status::Ok);
        let reached = [
            door.data.reads.compilations.load(Ordering::SeqCst),
            door.data.executor.executions.load(Ordering::SeqCst),
        ];
        assert_eq!(reached, [round, round], "the door caches nothing");
    }
}

#[test]
fn api_1_1_the_refusals_are_those_of_the_core() {
    let door = Harness::start(Mode::Direct);
    let none = bearer(NO_SCOPE_TOKEN);
    let refused = [
        ("authorization", none.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &refused, QUESTION));
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let (request_id, status) = last_end(&door);
    assert_eq!(reply.problem()["request_id"], request_id.as_str());
    assert_eq!(
        status,
        accipiter_core::interfaces::Status::Error {
            code: reply.code().into()
        }
    );
    let forged = door.send(request(
        "POST",
        "/v1/query",
        &[("authorization", "Bearer forged")],
        "",
    ));
    assert_eq!(forged.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        door.events.codes(),
        ["ACC_IDN_SCOPE_INSUFFICIENT", "ACC_IDN_TOKEN_MALFORMED"]
    );
}
