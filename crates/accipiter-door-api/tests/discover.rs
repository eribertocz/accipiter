//! The values of a field, the freshness, the capabilities and the explanation of a question over
//! HTTP, with the test components of the core (DIS-5 to DIS-8, API-2.3a).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;

use accipiter_core::Scope;
use accipiter_core::interfaces::{ActiveModelState, AuditEvent};
use accipiter_door_api::DEFAULT_HELD_BYTES;
use accipiter_door_api::routes::ROUTES;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const DISCOVER: &[Scope] = &[Scope::Discover];
const BOTH: &[Scope] = &[Scope::Discover, Scope::Query];

/// Sends `body` to `POST path` with exactly `scopes` and the headers `extra`.
fn post(door: &Harness, path: &str, scopes: &[Scope], body: &str, extra: &[(&str, &str)]) -> Reply {
    let token = bearer(&token_with(scopes));
    let mut headers = vec![
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    headers.extend_from_slice(extra);
    door.send(request("POST", path, &headers, body))
}

fn get(door: &Harness, path: &str, scopes: &[Scope]) -> Reply {
    door.get(path, &[("authorization", &bearer(&token_with(scopes)))])
}

fn values(door: &Harness, body: &Value) -> Reply {
    post(door, "/v1/values", BOTH, &body.to_string(), &[])
}

fn document(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap()
}

fn query() -> Value {
    json!({"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": ["sales.n"]}})
}

/// The `asked.action` of the end records of the discover functions.
fn actions(door: &Harness) -> Vec<&'static str> {
    let events = door.data.audit.events();
    let action = |event: &AuditEvent| match event {
        AuditEvent::DiscoverEnd(end) => Some(end.action),
        _ => None,
    };
    events.iter().filter_map(action).collect()
}

#[test]
fn dis_5_3a_the_values_are_a_json_result_that_states_whether_there_may_be_more() {
    let door = Harness::start(Mode::Direct);
    for (limit, may_have_more) in [(Some(3), true), (Some(4), false), (None, false)] {
        let mut body = json!({"field": DESCRIBED_FIELD, "contains": "nor", "filter": "A.B > 1"});
        if let Some(limit) = limit {
            body["limit"] = json!(limit);
        }
        let reply = values(&door, &body);
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header("content-type"), Some("application/json"));
        let document = document(&reply);
        assert_eq!(document["contract"], "accipiter.result");
        assert_eq!(document["contract_version"], "1.1.0");
        assert_eq!(document["rows"], json!([[1], [2], [3]]));
        assert_eq!(document["may_have_more"], may_have_more);
        let kept = format!("/v1/receipts/{}", document["request_id"].as_str().unwrap());
        let kept = get(&door, &kept, &[Scope::Query]);
        assert_eq!(kept.body, document["receipt"].as_str().unwrap().as_bytes());
    }
    let asked = door.data.discover.values_asked.lock().unwrap().clone();
    assert_eq!(asked[0].contains.as_deref(), Some("nor"));
    assert_eq!(asked[0].filter.as_deref(), Some("A.B > 1"));
    assert_eq!(asked[2].limit, VALUES_MAX);
}

#[test]
fn dis_5_3a_no_other_answer_states_whether_there_may_be_more() {
    let door = Harness::start(Mode::Direct);
    let mut body = query();
    body["result_format"] = json!("json");
    let reply = post(&door, "/v1/query", BOTH, &body.to_string(), &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(document(&reply).get("may_have_more"), None);
}

// Covers: behavior/discover/values-and-freshness.md#3
#[test]
fn dis_5_2_the_values_need_both_scopes() {
    let door = Harness::start(Mode::Direct);
    let body = json!({"field": DESCRIBED_FIELD}).to_string();
    for scopes in [&[][..], DISCOVER, &[Scope::Query]] {
        let reply = post(&door, "/v1/values", scopes, &body, &[]);
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    }
    assert_eq!(actions(&door), ["fieldValues"; 3]);
    assert_eq!(door.data.executor.executions.load(Ordering::SeqCst), 0);
}

#[test]
fn dis_3_1b_a_body_that_is_not_valid_names_its_location_and_is_recorded() {
    let door = Harness::start(Mode::Direct);
    let cases = [
        ("[]", ""),
        ("", ""),
        ("{", ""),
        ("{}", "/field"),
        (r#"{"field": 1}"#, "/field"),
        (r#"{"field": "A.B", "other": 1}"#, "/other"),
        (r#"{"field": "A.B", "limit": 1001}"#, "/limit"),
    ];
    for (body, location) in cases {
        let reply = post(&door, "/v1/values", BOTH, body, &[]);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.code(), "ACC_DIS_REQUEST_INVALID", "{body}");
        assert_eq!(reply.problem()["location"], location, "{body}");
    }
    assert_eq!(actions(&door), vec!["fieldValues"; cases.len()]);
    assert!(door.data.discover.values_asked.lock().unwrap().is_empty());
}

#[test]
fn dis_3_1b_a_body_over_the_maximum_is_too_large_as_in_a_query() {
    let door = Harness::start(Mode::Direct);
    let long = json!({"field": "x".repeat(1024 * 1024)}).to_string();
    let operator = &[Scope::Operate][..];
    for (path, scopes) in [("/v1/values", BOTH), ("/v1/explain", operator)] {
        let reply = post(&door, path, scopes, &long, &[]);
        assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
    }
    assert_eq!(actions(&door), ["fieldValues", "explain"]);
}

#[test]
fn api_2_3a_a_ticket_in_two_places_or_twice_is_malformed() {
    let door = Harness::start(Mode::Direct);
    let mut explained = query();
    explained["session"] = json!("ticket");
    let valued = json!({"field": DESCRIBED_FIELD, "session": "ticket"});
    let operator = &[Scope::Operate][..];
    for (path, scopes, body) in [
        ("/v1/values", BOTH, valued),
        ("/v1/explain", operator, explained),
    ] {
        let body = body.to_string();
        assert_eq!(post(&door, path, scopes, &body, &[]).status, StatusCode::OK);
        let header = ("accipiter-session", "ticket");
        for (headers, location) in [(&[header][..], "/session"), (&[header; 2], "")] {
            let reply = post(&door, path, scopes, &body, headers);
            assert_eq!(reply.code(), "ACC_REC_REQUEST_MALFORMED", "{path}");
            assert_eq!(reply.problem()["location"], location, "{path}");
        }
    }
    // The form of the body answers first (DIS-3.1c).
    let ranged = json!({"field": DESCRIBED_FIELD, "limit": 0, "session": "ticket"}).to_string();
    let header = [("accipiter-session", "ticket")];
    let reply = post(&door, "/v1/values", BOTH, &ranged, &header);
    assert_eq!(reply.code(), "ACC_DIS_REQUEST_INVALID");
    assert_eq!(reply.problem()["location"], "/limit");
}

/// Each body has its ticket in two places too; its text or its limit answers first.
#[test]
fn dis_3_1c_both_searches_check_the_text_and_the_limit_before_the_ticket() {
    let door = Harness::start(Mode::Direct);
    let long = "a".repeat(201);
    let (by_text, by_value) = ("/v1/catalog/search", "/v1/values/search");
    let invalid = "ACC_DIS_REQUEST_INVALID";
    for (path, body, code, location) in [
        (
            by_text,
            json!({"text": long}),
            "ACC_DIS_SEARCH_TOO_LONG",
            json!(null),
        ),
        (by_text, json!({"text": "-"}), invalid, json!("/text")),
        (
            by_text,
            json!({"text": "energy", "limit": 0}),
            invalid,
            json!("/limit"),
        ),
        (
            by_text,
            json!({"text": "energy"}),
            "ACC_REC_REQUEST_MALFORMED",
            json!("/session"),
        ),
        (
            by_value,
            json!({"text": long}),
            "ACC_DIS_SEARCH_TOO_LONG",
            json!(null),
        ),
        (by_value, json!({"text": "-"}), invalid, json!("/text")),
        (
            by_value,
            json!({"text": "energy"}),
            "ACC_REC_REQUEST_MALFORMED",
            json!("/session"),
        ),
    ] {
        let mut body = body;
        body["session"] = json!("ticket");
        let ticket = [("accipiter-session", "ticket")];
        let reply = post(&door, path, BOTH, &body.to_string(), &ticket);
        assert_eq!(reply.code(), code, "{path} {body}");
        assert_eq!(reply.problem()["location"], location, "{path} {body}");
    }
}

#[test]
fn dis_5_3a_a_field_out_of_the_catalog_is_not_found() {
    let door = Harness::start(Mode::Direct);
    let reply = values(&door, &json!({"field": "ZONES.SECRET"}));
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_DIS_NOT_FOUND");
    assert_eq!(problem["title"], "The element does not exist.");
    assert!(!problem.to_string().contains("SECRET"));
}

#[test]
fn dis_6_1a_the_freshness_has_the_publication_and_every_member_of_each_dataset() {
    let door = Harness::start(Mode::Direct);
    let reply = get(&door, "/v1/freshness", DISCOVER);
    assert_eq!(reply.status, StatusCode::OK);
    let expected = json!({
        "publication": {"manifest_id": "4bf92f3577b34da6a3ce929d0e0e4736",
            "published_at": "2026-11-28T06:00:00Z"},
        "datasets": [
            {"dataset": "ZONES", "data_as_of": "2026-11-29T11:58:00.000Z",
             "target_seconds": 3600, "age_seconds": 120, "meets_target": true,
             "status": "healthy"},
            {"dataset": "READINGS_LIVE", "data_as_of": null, "target_seconds": null,
             "age_seconds": null, "meets_target": null, "status": "unknown"},
        ],
    });
    assert_eq!(document(&reply), expected);
    assert_eq!(actions(&door), ["freshness"]);
    let refused = get(&door, "/v1/freshness", &[Scope::Query]);
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
}

#[test]
fn dis_7_2_the_capabilities_need_no_scope_and_no_model() {
    let door = Harness::start(Mode::Direct);
    *door.data.models.0.lock().unwrap() = ActiveModelState::None;
    let reply = get(&door, "/v1/capabilities", &[]);
    assert_eq!(reply.status, StatusCode::OK);
    let document = document(&reply);
    assert_eq!(document["contract"], "accipiter.capabilities");
    assert_eq!(document.get("jobs"), None);
    assert_eq!(
        door.get("/v1/capabilities", &[]).status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(actions(&door), ["capabilities"; 2]);
}

/// The operations that no door without jobs offers (JOB-1.6).
const OF_THE_JOBS: [&str; 12] = [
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

/// The operations of the table that answer something else than a missing scope or a function
/// not served yet to an identity with exactly `scopes`, sorted; without those of the jobs when the
/// door has none (JOB-1.6).
fn callable((door, has_jobs): (&Harness, bool), scopes: &[Scope]) -> Vec<&'static str> {
    let mut callable: Vec<&str> = ROUTES
        .iter()
        .filter(|route| {
            let path = route.path().as_str();
            let path = path.replace("{id}", "abc").replace("{version}", "3");
            let path = path.replace("{n}", "1");
            let method = route.method().http_name();
            let token = bearer(&token_with(scopes));
            let headers = [
                ("authorization", token.as_str()),
                ("content-type", "application/json"),
            ];
            let reply = door.send(request(method, &path, &headers, ""));
            let is_refused = matches!(reply.status.as_u16(), 403 | 501);
            !is_refused && (has_jobs || !OF_THE_JOBS.contains(&route.operation()))
        })
        .map(|route| route.operation())
        .collect();
    callable.sort_unstable();
    callable
}

#[test]
fn dis_7_1a_the_functions_are_exactly_those_the_scopes_can_call() {
    let one_each = Scope::ALL.map(|scope| vec![scope]);
    let sets = [vec![], BOTH.to_vec(), Scope::ALL.to_vec()];
    let sets: Vec<_> = sets.into_iter().chain(one_each).collect();
    let (with_jobs, _, _) = Harness::start_with_jobs(&JOBS, DEFAULT_HELD_BYTES);
    for (door, has_jobs) in [(Harness::start(Mode::Direct), false), (with_jobs, true)] {
        for scopes in &sets {
            let reply = get(&door, "/v1/capabilities", scopes);
            let listed = document(&reply)["functions"].clone();
            let callable = callable((&door, has_jobs), scopes);
            assert_eq!(listed, json!(callable), "{scopes:?}");
        }
    }
}

#[test]
fn dis_8_1_aud_8_5_one_scope_of_two_is_enough_for_explain_and_for_usage() {
    let door = Harness::start(Mode::Direct);
    let body = query().to_string();
    for (scope, explains, reads_usage) in [
        (Scope::Audit, true, false),
        (Scope::Operate, true, true),
        (Scope::Admin, false, true),
        (Scope::Query, false, false),
        (Scope::Discover, false, false),
    ] {
        let explained = post(&door, "/v1/explain", &[scope], &body, &[]);
        assert_eq!(explained.status == StatusCode::OK, explains, "{scope:?}");
        assert_eq!(explained.status == StatusCode::FORBIDDEN, !explains);
        let usage = get(&door, "/v1/usage", &[scope]);
        assert_eq!(
            usage.status != StatusCode::FORBIDDEN,
            reads_usage,
            "{scope:?}"
        );
        let listed = document(&get(&door, "/v1/capabilities", &[scope]))["functions"].clone();
        let lists = |name: &str| listed.as_array().unwrap().contains(&json!(name));
        assert_eq!(lists("explain"), explains, "{scope:?}");
        assert_eq!(lists("usage"), reads_usage, "{scope:?}");
    }
}

#[test]
fn dis_8_1a_the_explanation_leaves_without_change_and_nothing_executes() {
    let door = Harness::start(Mode::Direct);
    let body = query().to_string();
    let reply = post(&door, "/v1/explain", &[Scope::Audit], &body, &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.body, EXPLANATION.as_bytes());
    assert_eq!(door.data.executor.executions.load(Ordering::SeqCst), 0);
    let events = door.data.audit.events();
    assert!(matches!(events.as_slice(), [AuditEvent::AuditRead(_)]));
}

#[test]
fn dis_8_1a_a_request_to_explain_is_checked_as_a_query_is() {
    let door = Harness::start(Mode::Direct);
    let with = |name: &str, value: Value| {
        let mut body = query();
        body[name] = value;
        body.to_string()
    };
    let cases = [
        ("[]".to_owned(), "ACC_REC_REQUEST_MALFORMED", ""),
        (
            with("unknown", json!(1)),
            "ACC_REC_REQUEST_MALFORMED",
            "/unknown",
        ),
        (with("sql", json!("SELECT 1")), "ACC_REC_QUERY_OR_SQL", ""),
    ];
    for (body, code, location) in &cases {
        let reply = post(&door, "/v1/explain", &[Scope::Audit], body, &[]);
        assert_eq!(reply.code(), *code, "{body}");
        assert_eq!(reply.problem()["location"], *location, "{body}");
    }
    assert_eq!(actions(&door), vec!["explain"; cases.len()]);
    assert!(door.data.discover.explained.lock().unwrap().is_empty());
    let background = with("allow_background", json!(true));
    let reply = post(&door, "/v1/explain", &[Scope::Audit], &background, &[]);
    assert_eq!(reply.status, StatusCode::OK);
}

#[test]
fn dis_1_7a_a_check_before_the_scopes_is_recorded_once_with_the_function() {
    let door = Harness::start(Mode::Direct);
    let unknown = get(&door, "/v1/freshness?page=1", DISCOVER);
    assert_eq!(unknown.code(), "ACC_API_UNKNOWN_PARAMETER");
    let anonymous = door.get("/v1/freshness", &[]);
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    assert_eq!(actions(&door), ["freshness"; 2]);
}

#[test]
fn dis_9_5_the_search_by_value_answers_its_three_members_and_reads_only_its_body() {
    let door = Harness::start(Mode::Direct);
    let search = |body: &str| post(&door, "/v1/values/search", BOTH, body, &[]);
    let found = search(r#"{"text": "potosi"}"#);
    assert_eq!(found.status, StatusCode::OK);
    let expected = json!({"matches": [], "may_have_more": false, "excluded_fields": []});
    assert_eq!(document(&found), expected);
    for (body, location) in [
        (r#"{"text": "-"}"#, "/text"),
        (r#"{"text": "potosi", "limit": 5}"#, "/limit"),
        ("{}", "/text"),
    ] {
        let refused = document(&search(body));
        assert_eq!(refused["code"], "ACC_DIS_REQUEST_INVALID", "{body}");
        assert_eq!(refused["location"], location, "{body}");
    }
    assert_eq!(actions(&door), ["searchValues"; 4]);
    for scope in BOTH {
        let body = r#"{"text": "potosi"}"#;
        let refused = post(&door, "/v1/values/search", &[*scope], body, &[]);
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
}
