//! LIM-10 and LIM-2.7: the maximum of requests in progress, and the places kept for the operation
//! and administration functions.

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_core::ClientLimits;
use accipiter_core::Scope;
use axum::http::StatusCode;
use common::memory::Door;
use common::*;
use tokio::io::{AsyncWriteExt, DuplexStream};

const OVERLOADED: &str = "ACC_LIM_OVERLOADED";

/// A door that answers at most sixteen requests at once.
async fn door() -> Door {
    let limits = ClientLimits {
        max_in_flight_requests: 16,
        ..ClientLimits::default()
    };
    Door::open_within(Mode::Upstream(None), limits).await
}

/// The answer to `method` `path` with `token`.
async fn send(door: &Door, method: &str, path: &str, token: &str) -> Reply {
    let authorization = bearer(token);
    let headers = [("authorization", authorization.as_str())];
    http1(door.connect(), request(method, path, &headers, "")).await
}

/// `count` requests to `target` whose bodies never arrive, in progress in `door`.
async fn in_progress(door: &Door, target: &str, count: usize) -> Vec<DuplexStream> {
    let head = format!(
        "{target} HTTP/1.1\r\nhost: accipiter.test.example\r\n\
         content-type: application/json\r\ncontent-length: 10\r\n\r\n"
    );
    let mut open = Vec::new();
    for _ in 0..count {
        let mut stream = door.connect();
        stream.write_all(head.as_bytes()).await.unwrap();
        open.push(stream);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    open
}

// Covers: behavior/limits/lanes-and-fairness.md#16
#[test]
fn lim_10_1_a_request_over_the_maximum_is_refused_before_any_other_work() {
    runtime().block_on(async {
        let door = door().await;
        let open = in_progress(&door, "POST /v1/query", 16).await;
        let refused = send(&door, "GET", "/v1/capabilities", FORGED_SIGNATURE).await;
        assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(refused.code(), OVERLOADED);
        assert_eq!(refused.header("retry-after"), Some("1"));
        assert!(refused.header("accipiter-request-id").is_some());
        assert_eq!(refused.problem()["retry_after_seconds"], 1);
        assert_eq!(door.events.records(), [], "the token was validated");
        assert_eq!(door.data.audit.events(), []);
        for path in ["/healthz", "/readyz"] {
            let health = send(&door, "GET", path, "").await;
            assert_eq!(health.status, StatusCode::OK, "{path}");
        }
        drop(open);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let served = send(&door, "GET", "/v1/capabilities", QUERY_TOKEN).await;
        assert_eq!(served.status, StatusCode::OK);
    });
}

#[test]
fn lim_10_1_a_request_is_in_progress_until_the_last_byte_of_its_answer() {
    runtime().block_on(async {
        let door = door().await;
        door.data.set(Behavior::Many {
            count: 4,
            rows: 131_072,
        });
        let body = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {"metrics": ["sales.n"]}, "result_format": "arrow"}"#;
        let head = format!(
            "POST /v1/query HTTP/1.1\r\nhost: accipiter.test.example\r\nauthorization: {}\r\n\
             content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            bearer(QUERY_TOKEN),
            body.len()
        );
        let mut unread = Vec::new();
        for _ in 0..16 {
            let mut stream = door.connect();
            stream.write_all(head.as_bytes()).await.unwrap();
            unread.push(stream);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let refused = send(&door, "GET", "/v1/capabilities", QUERY_TOKEN).await;
        assert_eq!(refused.code(), OVERLOADED);
    });
}

// Covers: behavior/limits/lanes-and-fairness.md#5
#[test]
fn lim_10_2_an_operator_cancels_while_every_place_is_taken() {
    runtime().block_on(async {
        let door = door().await;
        door.data.set(Behavior::UntilCancelled);
        let queried = {
            let stream = door.connect();
            let authorization = bearer(OTHER_QUERY_TOKEN);
            let headers = [
                ("authorization", authorization),
                ("content-type", "application/json".to_owned()),
            ];
            let headers = headers
                .each_ref()
                .map(|(name, value)| (*name, value.as_str()));
            let body = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
                "query": {"metrics": ["sales.n"]}, "result_format": "arrow"}"#;
            tokio::spawn(http1(stream, request("POST", "/v1/query", &headers, body)))
        };
        let mut running = None;
        while running.is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
            running = door.data.statuses.running();
        }
        let _open = in_progress(&door, "POST /v1/query", 15).await;
        let refused = send(&door, "GET", "/v1/capabilities", QUERY_TOKEN).await;
        assert_eq!(refused.code(), OVERLOADED);
        let path = format!("/v1/requests/{}", running.unwrap());
        let operator = token_with(&[Scope::Query, Scope::Operate]);
        let cancelled = send(&door, "DELETE", &path, &operator).await;
        assert_eq!(cancelled.status, StatusCode::ACCEPTED);
        assert_eq!(queried.await.unwrap().code(), "ACC_REC_CANCELLED");
    });
}

#[test]
fn lim_10_2_the_places_of_the_operation_functions_are_not_more_than_sixty_four() {
    runtime().block_on(async {
        let door = door().await;
        let _open = in_progress(&door, "POST /v1/query", 16).await;
        let _more = in_progress(&door, "POST /v1/admin/cache/purge", 64).await;
        let refused = send(&door, "GET", "/v1/admin/cache", ADMIN_TOKEN).await;
        assert_eq!(refused.code(), OVERLOADED);
        assert_eq!(door.data.audit.events(), []);
    });
}

#[test]
fn lim_2_7_an_administration_function_is_answered_while_every_place_is_taken() {
    runtime().block_on(async {
        let door = door().await;
        let _open = in_progress(&door, "POST /v1/query", 16).await;
        for _ in 0..70 {
            let served = send(&door, "GET", "/v1/admin/cache", ADMIN_TOKEN).await;
            assert_eq!(served.status, StatusCode::OK, "{:?}", served.problem());
        }
    });
}
