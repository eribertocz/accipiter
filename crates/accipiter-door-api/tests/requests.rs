//! `GET /v1/requests/{id}` and `DELETE /v1/requests/{id}` over HTTP, with the test components of
//! the data request path behind the core (API-6, ERR-1.7).

#![cfg(test)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

fn query(door: &Harness, format: &str) -> Reply {
    let body = format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}, "result_format": "{format}"}}"#
    );
    let authorization = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    door.send(request("POST", "/v1/query", &headers, &body))
}

fn on_request(door: &Harness, method: &str, request_id: &str, token: &str) -> Reply {
    let authorization = bearer(token);
    let path = format!("/v1/requests/{request_id}");
    door.send(request(
        method,
        &path,
        &[("authorization", authorization.as_str())],
        "",
    ))
}

fn document(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap()
}

#[test]
fn api_6_1_the_owner_reads_the_status_of_a_request() {
    let door = Harness::start(Mode::Direct);
    let queried = query(&door, "json");
    let request_id = queried.header("accipiter-request-id").unwrap();
    let reply = on_request(&door, "GET", request_id, QUERY_TOKEN);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(
        document(&reply),
        json!({
            "request_id": request_id,
            "status": "succeeded",
            "queue_position": null,
            "rows_sent": 3,
            "bytes_sent": 24,
            "error": null,
        })
    );
}

#[test]
fn api_6_1_another_identity_and_an_unknown_request_get_the_same_404() {
    let door = Harness::start(Mode::Direct);
    let queried = query(&door, "arrow");
    let request_id = queried.header("accipiter-request-id").unwrap();
    let without_id = |reply: &Reply| {
        let mut problem = reply.problem();
        problem.as_object_mut().unwrap().remove("request_id");
        problem
    };
    let other = on_request(&door, "GET", request_id, OTHER_QUERY_TOKEN);
    let unknown = on_request(
        &door,
        "GET",
        "01890a5d-ac96-774b-bcce-b302099a8057",
        QUERY_TOKEN,
    );
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(other.code(), "ACC_REC_REQUEST_NOT_FOUND");
    assert_eq!(without_id(&other), without_id(&unknown));
    assert_eq!(other.headers.len(), unknown.headers.len());
    let cancel = on_request(&door, "DELETE", request_id, OTHER_QUERY_TOKEN);
    assert_eq!(without_id(&cancel), without_id(&unknown));
}

#[test]
fn api_6_2_a_request_that_ended_answers_200_with_its_final_status() {
    let door = Harness::start(Mode::Direct);
    let queried = query(&door, "json");
    let request_id = queried.header("accipiter-request-id").unwrap();
    let before = on_request(&door, "GET", request_id, QUERY_TOKEN);
    let reply = on_request(&door, "DELETE", request_id, QUERY_TOKEN);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(document(&reply), document(&before));
    assert!(door.data.statuses.marks.lock().unwrap().is_empty());
}

#[test]
fn api_6_2_a_running_request_is_cancelled_with_202() {
    let door = Harness::start(Mode::Direct);
    door.data.set(Behavior::UntilCancelled);
    let (cancelled, queried) = std::thread::scope(|scope| {
        let pending = scope.spawn(|| query(&door, "arrow"));
        let mut running = None;
        for _ in 0..500 {
            running = door.data.statuses.running();
            if running.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let request_id = running.unwrap().to_string();
        let cancelled = on_request(&door, "DELETE", &request_id, QUERY_TOKEN);
        (cancelled, pending.join().unwrap())
    });
    assert_eq!(cancelled.status, StatusCode::ACCEPTED);
    let body = document(&cancelled);
    assert_eq!(body["status"], "running");
    assert_eq!(body["error"], Value::Null);
    assert_eq!(queried.code(), "ACC_REC_CANCELLED");
    let request_id = queried.header("accipiter-request-id").unwrap();
    let after = document(&on_request(&door, "GET", request_id, QUERY_TOKEN));
    assert_eq!(after["status"], "cancelled");
    assert_eq!(after["error"]["code"], "ACC_REC_CANCELLED");
}
