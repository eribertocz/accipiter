//! The routes of the jobs, the preference `wait`, the header `Idempotency-Key` and the move of a
//! query to the background, over HTTP (JOB-1 to JOB-4, REC-8.4, REC-10, API-3.2).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_core::Scope;
use accipiter_core::interfaces::{AuditEvent, ExecutionFailure, Status};
use accipiter_door_api::DEFAULT_HELD_BYTES;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// What may use the jobs (JOB-4.1).
const BOTH: &[Scope] = &[Scope::Query, Scope::Background];

const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"metrics": ["sales.n"]}, "result_format": "json"}"#;

/// [`QUESTION`] with the members `members`.
fn question(members: &str) -> String {
    QUESTION.replacen('{', &format!("{{{members}, "), 1)
}

/// A door that offers jobs.
fn with_jobs() -> (Harness, Arc<MemoryJobs>, Arc<MemoryKeys>) {
    Harness::start_with_jobs(&JOBS, DEFAULT_HELD_BYTES)
}

/// The answer of `door` to `method path` with the scopes of the jobs, `extra` headers and `body`.
fn ask(door: &Harness, method: &str, path: &str, extra: &[(&str, &str)], body: &str) -> Reply {
    let token = bearer(&token_with(BOTH));
    let mut headers = vec![
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    headers.extend_from_slice(extra);
    door.send(request(method, path, &headers, body))
}

/// The identifier of the job that `body` creates.
fn create(door: &Harness, body: &str) -> String {
    let reply = ask(door, "POST", "/v1/jobs", &[], body);
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    job_id(&reply)
}

/// The JSON document of `reply`.
fn document(reply: &Reply) -> Value {
    assert_eq!(reply.header("content-type"), Some("application/json"));
    serde_json::from_slice(&reply.body).unwrap()
}

/// The identifier of the job that `reply` carries, which its `Location` names.
fn job_id(reply: &Reply) -> String {
    let job = document(reply);
    assert_eq!(job["contract"], "accipiter.job");
    let job_id = job["job_id"].as_str().unwrap().to_owned();
    let location = format!("/v1/jobs/{job_id}");
    assert_eq!(reply.header("location"), Some(location.as_str()));
    job_id
}

/// The status of `job_id` once it is `state`.
fn until(door: &Harness, job_id: &str, state: &str) -> Value {
    let mut job = Value::Null;
    for _ in 0..3_000 {
        let reply = ask(door, "GET", &format!("/v1/jobs/{job_id}"), &[], "");
        job = document(&reply);
        if job["state"] == state {
            return job;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it is not {state}: {job}");
}

/// Makes the executions of `door` wait until they are released, and then fail.
fn hold(door: &Harness) {
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdEngineError);
    door.data.set(Behavior::FailOnceReleased(failure));
}

// Covers: behavior/jobs/background.md#1
#[test]
fn job_1_1_a_job_is_created_followed_and_collected() {
    let (door, _, _) = with_jobs();
    let job_id = create(&door, QUESTION);
    let job = until(&door, &job_id, "succeeded");
    assert!(job["result_expires_at"].is_string(), "{job}");
    let path = format!("/v1/jobs/{job_id}/result");
    let result = ask(&door, "GET", &path, &[], "");
    assert_eq!(result.status, StatusCode::OK);
    let result = document(&result);
    assert_eq!(result["rows"], json!([[1], [2], [3]]));
    let direct = ask(&door, "POST", "/v1/query", &[], QUESTION);
    let fingerprint = |receipt: &Value| {
        let receipt = receipt.as_str().unwrap().to_owned();
        receipt.rsplit('.').next().unwrap().to_owned()
    };
    let direct = document(&direct);
    assert_eq!(
        fingerprint(&result["receipt"]),
        fingerprint(&direct["receipt"])
    );
    let listed = document(&ask(&door, "GET", "/v1/jobs", &[], ""));
    assert_eq!(listed["jobs"][0]["job_id"], job_id.as_str());
    assert_eq!(listed["jobs"].as_array().unwrap().len(), 1);
}

#[test]
fn job_3_1_a_result_has_the_format_that_its_request_asked_for() {
    let (door, _, _) = with_jobs();
    let job_id = create(&door, &QUESTION.replace("json", "arrow"));
    until(&door, &job_id, "succeeded");
    let path = format!("/v1/jobs/{job_id}/result");
    let arrow = ask(&door, "GET", &path, &[], "");
    assert_eq!(arrow.status, StatusCode::OK);
    let media_type = "application/vnd.apache.arrow.stream";
    assert_eq!(arrow.header("content-type"), Some(media_type));
    let refused = ask(&door, "GET", &path, &[("accept", "application/json")], "");
    assert_eq!(refused.status, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(refused.code(), "ACC_API_NOT_ACCEPTABLE");
}

// Covers: behavior/jobs/background.md#16
#[test]
fn job_1_6_without_jobs_nothing_is_created_and_no_job_exists() {
    let door = Harness::start(Mode::Direct);
    let all = bearer(ALL_TOKEN);
    let headers = [
        ("authorization", all.as_str()),
        ("content-type", "application/json"),
    ];
    for path in ["/v1/jobs", "/v1/exports", "/v1/pages", "/v1/batch"] {
        let none = bearer(NO_SCOPE_TOKEN);
        let refused = door.send(request("POST", path, &[("authorization", &none)], ""));
        assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT", "{path}");
        let reply = door.send(request("POST", path, &headers, "{}"));
        assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(reply.code(), "ACC_JOB_NOT_ENABLED", "{path}");
        let Some(AuditEvent::RequestEnd(end)) = door.data.audit.events().pop() else {
            panic!("{path} leaves a record");
        };
        let code = "ACC_JOB_NOT_ENABLED".into();
        assert_eq!(end.status, Status::Error { code });
    }
    let id = "01890a5d-ac96-774b-bcce-b302099a8057";
    for (method, path) in [
        ("GET", format!("/v1/jobs/{id}")),
        ("DELETE", format!("/v1/jobs/{id}")),
        ("GET", format!("/v1/jobs/{id}/result")),
    ] {
        let reply = ask(&door, method, &path, &[], "");
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method} {path}");
        assert_eq!(reply.code(), "ACC_JOB_NOT_FOUND", "{method} {path}");
    }
    let allowed = question(r#""allow_background": true"#);
    let reply = ask(&door, "POST", "/v1/query", &[], &allowed);
    assert_eq!(reply.status, StatusCode::OK);
}

// Covers: behavior/jobs/background.md#4
#[test]
fn job_1_5_the_job_of_another_user_does_not_exist() {
    let (door, _, _) = with_jobs();
    let job_id = create(&door, QUESTION);
    until(&door, &job_id, "succeeded");
    let other = bearer(OTHER_QUERY_TOKEN);
    let headers = [("authorization", other.as_str())];
    for (method, path) in [
        ("GET", format!("/v1/jobs/{job_id}")),
        ("DELETE", format!("/v1/jobs/{job_id}")),
        ("GET", format!("/v1/jobs/{job_id}/result")),
    ] {
        let reply = door.send(request(method, &path, &headers, ""));
        assert_eq!(reply.code(), "ACC_JOB_NOT_FOUND", "{method} {path}");
    }
    let listed = door.get("/v1/jobs", &headers);
    assert_eq!(document(&listed), json!({"jobs": []}));
}

#[test]
fn job_4_1_creating_needs_the_two_scopes_and_following_only_that_of_queries() {
    let (door, _, _) = with_jobs();
    let query = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", query.as_str()),
        ("content-type", "application/json"),
    ];
    let refused = door.send(request("POST", "/v1/jobs", &headers, QUESTION));
    assert_eq!(refused.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    let job_id = create(&door, QUESTION);
    let followed = door.get(&format!("/v1/jobs/{job_id}"), &headers);
    assert_eq!(followed.status, StatusCode::OK);
}

// Covers: behavior/jobs/background.md#7
#[test]
fn job_2_5_the_status_waits_for_the_end_of_the_job() {
    let (door, _, _) = with_jobs();
    hold(&door);
    let job_id = create(&door, QUESTION);
    until(&door, &job_id, "running");
    let path = format!("/v1/jobs/{job_id}");
    let reply = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| ask(&door, "GET", &path, &[("prefer", "wait=20")], ""));
        std::thread::sleep(Duration::from_millis(50));
        door.data.executor.released.store(true, Ordering::SeqCst);
        waiting.join().unwrap()
    });
    assert_eq!(reply.header("preference-applied"), Some("wait=20"));
    assert_eq!(document(&reply)["state"], "failed");
    let longer = ask(&door, "GET", &path, &[("prefer", "wait=900")], "");
    assert_eq!(longer.header("preference-applied"), Some("wait=30"));
    let other = ask(&door, "GET", &path, &[("prefer", "respond-async")], "");
    assert_eq!(other.status, StatusCode::OK);
    assert_eq!(other.header("preference-applied"), None);
}

#[test]
fn job_2_7_a_running_job_is_cancelled_and_an_ended_one_stays() {
    let (door, _, _) = with_jobs();
    hold(&door);
    let job_id = create(&door, QUESTION);
    until(&door, &job_id, "running");
    let path = format!("/v1/jobs/{job_id}");
    let requested = ask(&door, "DELETE", &path, &[], "");
    assert_eq!(requested.status, StatusCode::ACCEPTED);
    assert_eq!(document(&requested)["job_id"], job_id.as_str());
    until(&door, &job_id, "cancelled");
    let ended = ask(&door, "DELETE", &path, &[], "");
    assert_eq!(ended.status, StatusCode::OK);
    assert_eq!(document(&ended)["state"], "cancelled");
}

// Covers: behavior/jobs/background.md#8
#[test]
fn job_2_8_a_repeated_creation_with_the_key_in_either_place_gives_the_same_job() {
    let (door, jobs, _) = with_jobs();
    let header = ask(
        &door,
        "POST",
        "/v1/jobs",
        &[("idempotency-key", "k-1")],
        QUESTION,
    );
    let body = question(r#""idempotency_key": "k-1""#);
    let field = ask(&door, "POST", "/v1/jobs", &[], &body);
    assert_eq!(field.status, StatusCode::ACCEPTED);
    assert_eq!(job_id(&header), job_id(&field));
    assert_eq!(jobs.jobs.lock().unwrap().len(), 1);
}

// Covers: behavior/jobs/background.md#3
#[test]
fn job_1_3_a_notification_address_is_an_unknown_field() {
    let (door, jobs, _) = with_jobs();
    let body = question(r#""notify_url": "https://client.test.example/done""#);
    let refused = ask(&door, "POST", "/v1/jobs", &[], &body);
    assert_eq!(refused.code(), "ACC_REC_REQUEST_MALFORMED");
    assert!(jobs.jobs.lock().unwrap().is_empty());
}

#[test]
fn rec_10_1_a_key_has_1_to_128_printable_ascii_characters() {
    let (door, _, _) = with_jobs();
    let body = |key: &str| question(&format!("\"idempotency_key\": {}", json!(key)));
    for key in ["", "caf\u{e9}", "a\tb", &"k".repeat(129)] {
        let refused = ask(&door, "POST", "/v1/query", &[], &body(key));
        assert_eq!(refused.code(), "ACC_REC_REQUEST_MALFORMED", "{key}");
    }
    for key in ["~", "a key", &"k".repeat(128)] {
        let answered = ask(&door, "POST", "/v1/query", &[], &body(key));
        assert_eq!(answered.status, StatusCode::OK, "{key}");
    }
}

#[test]
fn api_3_2_a_key_unlike_that_of_the_body_or_without_its_form_is_refused() {
    let (door, _, keys) = with_jobs();
    let body = question(r#""idempotency_key": "k-1""#);
    for path in ["/v1/query", "/v1/jobs"] {
        let other = ask(&door, "POST", path, &[("idempotency-key", "k-2")], &body);
        assert_eq!(other.code(), "ACC_API_IDEMPOTENCY_MISMATCH", "{path}");
        let long = "k".repeat(129);
        let repeated = [("idempotency-key", "k-1"), ("idempotency-key", "k-1")];
        for headers in [&[("idempotency-key", long.as_str())][..], &repeated] {
            let refused = ask(&door, "POST", path, headers, QUESTION);
            assert_eq!(refused.code(), "ACC_REC_REQUEST_MALFORMED", "{path}");
            assert_eq!(refused.problem()["location"], "/idempotency_key");
        }
    }
    assert!(keys.kept.lock().unwrap().is_empty());
    let equal = ask(
        &door,
        "POST",
        "/v1/query",
        &[("idempotency-key", "k-1")],
        &body,
    );
    assert_eq!(equal.status, StatusCode::OK);
    let conflict = ask(
        &door,
        "POST",
        "/v1/query",
        &[("idempotency-key", "k-1")],
        &QUESTION.replace("sales.n", "sales.m"),
    );
    assert_eq!(conflict.code(), "ACC_REC_IDEMPOTENCY_CONFLICT");
}

/// The failure of a query that reaches the timeout of its lane.
fn timeout() -> ExecutionFailure {
    ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded)
}

// Covers: behavior/jobs/background.md#14
#[test]
fn job_4_3a_a_query_that_reaches_its_timeout_answers_the_job_it_becomes() {
    for format in ["json", "arrow"] {
        let (door, _, _) = with_jobs();
        door.data.set(Behavior::Fail(vec![vec![1]], timeout()));
        let body = question(r#""allow_background": true"#).replace("json", format);
        let reply = ask(&door, "POST", "/v1/query", &[], &body);
        assert_eq!(reply.status, StatusCode::ACCEPTED, "{format}");
        let job_id = job_id(&reply);
        assert_eq!(reply.header("accipiter-request-id"), Some(job_id.as_str()));
        until(&door, &job_id, "failed");
    }
}

// Covers: behavior/jobs/background.md#22
#[test]
fn job_4_3a_a_query_whose_first_byte_left_ends_with_its_timeout() {
    let (door, jobs, _) = Harness::start_with_jobs(&JOBS, 65_536);
    door.data.set(Behavior::ManyThenFail {
        count: 24,
        rows: 262_144,
        failure: timeout(),
    });
    let token = bearer(&token_with(BOTH));
    let headers = [
        ("authorization", token.as_str()),
        ("content-type", "application/json"),
    ];
    let body = question(r#""allow_background": true"#).replace("json", "arrow");
    let asked = request("POST", "/v1/query", &headers, &body);
    let answer = door.send_streaming(asked, b"http/1.1");
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body, Err(()));
    assert!(jobs.jobs.lock().unwrap().is_empty());
}
