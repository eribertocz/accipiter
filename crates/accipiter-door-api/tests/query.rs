//! `POST /v1/query` and `GET /v1/receipts/{id}` over HTTP, with the test components of the data
//! request path behind the core (API-3, API-4, REC-4.1, REC-12.1, RCP-3.5, ERR-1.7, ERR-1.8).

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::interfaces::ActiveModelState;
use accipiter_core::interfaces::ExecutionFailure;
use arrow::array::{Array, Int64Array};
use arrow::ipc::reader::StreamReader;
use axum::http::StatusCode;
use common::*;

/// The end-of-stream marker of the Arrow IPC stream format.
const END_OF_STREAM: [u8; 8] = [0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0];

/// Rows of 8 bytes in one batch of the test executor: 2 MiB.
const BATCH_ROWS: usize = 262_144;

fn body(format: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}, "result_format": "{format}"}}"#
    )
}

fn query_headers(token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("authorization", bearer(token)),
        ("content-type", "application/json".to_owned()),
    ]
}

fn post(door: &Harness, format: &str, extra: &[(&str, &str)]) -> Reply {
    let headers = query_headers(QUERY_TOKEN);
    let mut all: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    all.extend_from_slice(extra);
    door.send(request("POST", "/v1/query", &all, &body(format)))
}

fn receipt_of(door: &Harness, request_id: &str, token: &str) -> Reply {
    door.get(
        &format!("/v1/receipts/{request_id}"),
        &[("authorization", &bearer(token))],
    )
}

/// The values of the column `n` of an Arrow IPC stream.
fn values(stream: &[u8]) -> Vec<i64> {
    StreamReader::try_new(stream, None)
        .unwrap()
        .flat_map(|batch| {
            let batch = batch.unwrap();
            let column = batch
                .column(0)
                .as_any()
                .downcast_ref::<Int64Array>()
                .unwrap();
            column.values().to_vec()
        })
        .collect()
}

/// The fingerprint the test receipt names: its last part.
fn fingerprint(receipt: &str) -> &str {
    receipt.rsplit('.').next().unwrap()
}

#[test]
fn api_3_1_a_query_in_json_answers_the_result_document() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "json", &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(document["contract"], "accipiter.result");
    assert_eq!(
        document["request_id"],
        reply.header("accipiter-request-id").unwrap()
    );
    assert_eq!(
        document["columns"],
        serde_json::json!([{"name": "n", "type": "integer", "bits": 64, "signed": true,
                            "nullable": false}])
    );
    assert_eq!(document["rows"], serde_json::json!([[1], [2], [3]]));
}

#[test]
fn api_4_1_in_json_the_receipt_is_the_field_receipt() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "json", &[]);
    let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    let receipt = document["receipt"].as_str().unwrap();
    assert!(receipt.starts_with("receipt."), "{receipt}");
    let request_id = reply.header("accipiter-request-id").unwrap();
    let kept = receipt_of(&door, request_id, QUERY_TOKEN);
    assert_eq!(kept.status, StatusCode::OK);
    assert_eq!(
        kept.body,
        receipt.as_bytes(),
        "the kept receipt is the same"
    );
}

#[test]
fn api_4_1_a_json_result_whose_receipt_is_not_kept_is_the_error_of_the_store() {
    let door = Harness::start(Mode::Direct);
    door.data
        .kept
        .unavailable
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = post(&door, "json", &[]);
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.code(), "ACC_OPS_STORAGE_UNAVAILABLE");
    let problem = reply.problem();
    for member in ["rows", "columns", "receipt"] {
        assert_eq!(problem.get(member), None, "{member}");
    }
}

#[test]
fn api_3_5_a_small_arrow_result_is_one_complete_response_with_its_end_marker() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.header("content-type"),
        Some("application/vnd.apache.arrow.stream")
    );
    assert!(
        reply.header("content-length").is_some(),
        "held whole before the first byte"
    );
    assert!(reply.body.ends_with(&END_OF_STREAM));
    assert_eq!(values(&reply.body), [1, 2, 3]);
}

#[test]
fn api_4_2_the_receipt_of_an_arrow_result_is_read_by_its_owner_only() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[]);
    let request_id = reply.header("accipiter-request-id").unwrap();
    let receipt = receipt_of(&door, request_id, QUERY_TOKEN);
    assert_eq!(receipt.status, StatusCode::OK);
    assert_eq!(receipt.header("content-type"), Some("application/jose"));
    let text = String::from_utf8(receipt.body.clone()).unwrap();
    assert!(
        text.starts_with(&format!("receipt.{request_id}.")),
        "{text}"
    );
    let other = receipt_of(&door, request_id, OTHER_QUERY_TOKEN);
    let unknown = receipt_of(&door, "01890a5d-ac96-774b-bcce-b302099a8057", QUERY_TOKEN);
    let malformed = receipt_of(&door, "not-an-id", QUERY_TOKEN);
    for refused in [&other, &unknown, &malformed] {
        assert_eq!(refused.status, StatusCode::NOT_FOUND);
        assert_eq!(refused.code(), "ACC_RCP_NOT_FOUND");
    }
}

#[test]
fn err_1_7_another_identity_and_an_unknown_receipt_get_the_same_body() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[]);
    let request_id = reply.header("accipiter-request-id").unwrap();
    let without_id = |reply: &Reply| {
        let mut problem = reply.problem();
        problem.as_object_mut().unwrap().remove("request_id");
        problem
    };
    let other = receipt_of(&door, request_id, OTHER_QUERY_TOKEN);
    let unknown = receipt_of(&door, "01890a5d-ac96-774b-bcce-b302099a8057", QUERY_TOKEN);
    assert_eq!(without_id(&other), without_id(&unknown));
    assert_eq!(other.headers.len(), unknown.headers.len());
}

#[test]
fn rcp_3_5_the_same_request_has_the_same_fingerprint_in_arrow_and_json() {
    let door = Harness::start(Mode::Direct);
    let json = post(&door, "json", &[]);
    let document: serde_json::Value = serde_json::from_slice(&json.body).unwrap();
    let arrow = post(&door, "arrow", &[]);
    let receipt = receipt_of(
        &door,
        arrow.header("accipiter-request-id").unwrap(),
        QUERY_TOKEN,
    );
    let arrow_receipt = String::from_utf8(receipt.body).unwrap();
    assert_eq!(
        fingerprint(document["receipt"].as_str().unwrap()),
        fingerprint(&arrow_receipt)
    );
    door.data.set(Behavior::Many { count: 1, rows: 3 });
    let buffered = post(&door, "arrow", &[]);
    let buffered_receipt = receipt_of(
        &door,
        buffered.header("accipiter-request-id").unwrap(),
        QUERY_TOKEN,
    );
    door.data.set(Behavior::Many {
        count: 5,
        rows: BATCH_ROWS,
    });
    let streamed = door.send_streaming(
        request(
            "POST",
            "/v1/query",
            &owned(&query_headers(QUERY_TOKEN)),
            &body("arrow"),
        ),
        b"http/1.1",
    );
    assert!(streamed.body.is_ok());
    let id = streamed.headers["accipiter-request-id"].to_str().unwrap();
    let streamed_receipt = receipt_of(&door, id, QUERY_TOKEN);
    let rows = 5 * BATCH_ROWS;
    assert_eq!(
        fingerprint(&String::from_utf8(streamed_receipt.body).unwrap()),
        format!("fp-{rows}-{rows}")
    );
    assert_eq!(
        fingerprint(&String::from_utf8(buffered_receipt.body).unwrap()),
        "fp-3-3"
    );
}

fn owned<'a>(headers: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    headers
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect()
}

#[test]
fn api_3_6_past_the_margin_the_result_streams_with_status_200() {
    for protocol in [&b"http/1.1"[..], b"h2"] {
        let door = Harness::start(Mode::Direct);
        door.data.set(Behavior::Many {
            count: 6,
            rows: BATCH_ROWS,
        });
        let headers = query_headers(QUERY_TOKEN);
        let reply = door.send_streaming(
            request("POST", "/v1/query", &owned(&headers), &body("arrow")),
            protocol,
        );
        assert_eq!(reply.status, StatusCode::OK);
        assert!(reply.headers.get("content-length").is_none(), "streamed");
        let body = reply.body.unwrap();
        assert!(body.len() > 8 * 1024 * 1024);
        assert!(body.ends_with(&END_OF_STREAM));
        assert_eq!(values(&body).len(), 6 * BATCH_ROWS);
        let id = reply.headers["accipiter-request-id"].to_str().unwrap();
        assert_eq!(receipt_of(&door, id, QUERY_TOKEN).status, StatusCode::OK);
    }
}

#[test]
fn api_3_7_a_failure_after_data_left_cuts_the_stream_without_its_end_marker() {
    for protocol in [&b"http/1.1"[..], b"h2"] {
        let door = Harness::start(Mode::Direct);
        door.data.set(Behavior::ManyThenFail {
            count: 6,
            rows: BATCH_ROWS,
            failure: ExecutionFailure::Accipiter(ErrorCode::ExdEngineError),
        });
        let headers = query_headers(QUERY_TOKEN);
        let reply = door.send_streaming(
            request("POST", "/v1/query", &owned(&headers), &body("arrow")),
            protocol,
        );
        assert_eq!(reply.status, StatusCode::OK, "data had left");
        assert!(reply.body.is_err(), "the response is cut");
        let id = reply.headers["accipiter-request-id"].to_str().unwrap();
        let receipt = receipt_of(&door, id, QUERY_TOKEN);
        assert_eq!(receipt.status, StatusCode::NOT_FOUND, "API-4.4: no receipt");
    }
}

#[test]
fn api_4_4_the_receipt_of_a_failed_stream_is_absent() {
    let door = Harness::start(Mode::Direct);
    door.data.set(Behavior::Many {
        count: 6,
        rows: BATCH_ROWS,
    });
    door.data
        .kept
        .unavailable
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let headers = query_headers(QUERY_TOKEN);
    let reply = door.send_streaming(
        request("POST", "/v1/query", &owned(&headers), &body("arrow")),
        b"http/1.1",
    );
    assert!(
        reply.body.is_err(),
        "without its receipt the stream has no end marker"
    );
    let id = reply.headers["accipiter-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    door.data
        .kept
        .unavailable
        .store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        receipt_of(&door, &id, QUERY_TOKEN).code(),
        "ACC_RCP_NOT_FOUND"
    );
}

#[test]
fn api_3_5_a_failure_within_the_margin_is_a_clean_error_with_its_status() {
    let door = Harness::start(Mode::Direct);
    door.data.set(Behavior::Fail(
        vec![vec![1]],
        ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable),
    ));
    let reply = post(&door, "arrow", &[]);
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.code(), "ACC_EXD_SOURCE_UNAVAILABLE");
    assert_eq!(reply.header("retry-after"), Some("30"));
}

#[test]
fn api_3_9_json_is_never_left_halfway() {
    let door = Harness::start(Mode::Direct);
    door.data.set(Behavior::Fail(
        vec![vec![1], vec![2]],
        ExecutionFailure::Accipiter(ErrorCode::ExdEngineError),
    ));
    let reply = post(&door, "json", &[]);
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(reply.code(), "ACC_EXD_ENGINE_ERROR");
}

#[test]
fn api_3_4_the_body_goes_with_the_identity_encoding() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[("accept-encoding", "zstd, gzip")]);
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.header("content-encoding").is_none());
}

#[test]
fn api_3_3_accept_without_the_media_type_of_the_format_answers_406() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[("accept", "application/json")]);
    assert_eq!(reply.status, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(reply.code(), "ACC_API_NOT_ACCEPTABLE");
    assert_eq!(
        reply.header("content-type"),
        Some("application/problem+json")
    );
    assert_eq!(
        post(&door, "json", &[("accept", "application/*")]).status,
        StatusCode::OK
    );
    assert_eq!(
        post(&door, "arrow", &[("accept", "*/*")]).status,
        StatusCode::OK
    );
}

#[test]
fn api_3_2_the_idempotency_key_header_is_not_available_in_0_3_0() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "json", &[("idempotency-key", "k-1")]);
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_NOT_YET_AVAILABLE");
    assert_eq!(problem["operation"], "query");
    assert_eq!(problem["available_in"], "0.11.0");
}

#[test]
fn rec_4_1_a_malformed_body_without_a_valid_token_gets_the_identity_error() {
    let door = Harness::start(Mode::Direct);
    let json = [("content-type", "application/json")];
    let reply = door.send(request("POST", "/v1/query", &json, "{not json"));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
    let forged = bearer(FORGED_SIGNATURE);
    let headers = [("authorization", forged.as_str()), json[0]];
    let reply = door.send(request("POST", "/v1/query", &headers, "{not json"));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    let oversized = "x".repeat(1024 * 1024 + 1);
    let reply = door.send(request("POST", "/v1/query", &headers, &oversized));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_INVALID");
    let valid_owned = query_headers(QUERY_TOKEN);
    let valid = owned(&valid_owned);
    let reply = door.send(request("POST", "/v1/query", &valid, "{not json"));
    assert_eq!(reply.code(), "ACC_REC_REQUEST_MALFORMED");
    let reply = door.send(request("POST", "/v1/query", &valid, &oversized));
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
}

#[test]
fn err_1_8_every_code_of_the_path_is_a_problem_with_the_status_of_its_class() {
    let door = Harness::start(Mode::Direct);
    *door.data.models.0.lock().unwrap() = ActiveModelState::None;
    let reply = post(&door, "json", &[]);
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.code(), "ACC_REC_NO_ACTIVE_MODEL");
    assert_eq!(reply.problem()["class"], "unavailable");
    assert_eq!(reply.header("retry-after"), Some("30"));
    let none_owned = query_headers(NO_SCOPE_TOKEN);
    let none = owned(&none_owned);
    let reply = door.send(request("POST", "/v1/query", &none, &body("json")));
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
}

#[test]
fn api_9_2a_no_active_model_does_not_fail_readyz() {
    let door = Harness::start(Mode::Direct);
    *door.data.models.0.lock().unwrap() = ActiveModelState::None;
    assert_eq!(door.get("/readyz", &[]).status, StatusCode::OK);
    assert_eq!(post(&door, "arrow", &[]).code(), "ACC_REC_NO_ACTIVE_MODEL");
}

#[test]
fn rec_12_1_closing_the_connection_cancels_the_request() {
    let door = Harness::start(Mode::Direct);
    door.data.set(Behavior::UntilCancelled);
    let headers_owned = query_headers(QUERY_TOKEN);
    let headers = owned(&headers_owned);
    let sent = request("POST", "/v1/query", &headers, &body("arrow"));
    let address = door.address;
    runtime().block_on(async move {
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let stream = connect_tls(stream, &[&rustls::version::TLS13], &[b"http/1.1"])
            .await
            .unwrap();
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream))
                .await
                .unwrap();
        let connection = tokio::spawn(connection);
        let pending = tokio::spawn(async move { sender.send_request(sent).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        pending.abort();
        connection.abort();
    });
    for _ in 0..500 {
        if door
            .data
            .executor
            .cancelled
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the execution was not cancelled");
}

#[test]
fn api_4_3_the_stream_carries_no_metadata_per_batch() {
    let door = Harness::start(Mode::Direct);
    let reply = post(&door, "arrow", &[]);
    let reader = StreamReader::try_new(reply.body.as_slice(), None).unwrap();
    assert_eq!(reader.schema().metadata().len(), 0);
    for batch in reader {
        assert_eq!(batch.unwrap().schema().metadata().len(), 0);
    }
}

/// The request of [`body`] in `json`, presenting `ticket` in `session`.
fn body_with_ticket(ticket: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}, "result_format": "json",
            "session": "{ticket}"}}"#
    )
}

#[test]
fn ses_2_4_the_ticket_of_a_query_reaches_the_session_component() {
    let door = Harness::start(Mode::Direct);
    let headers = query_headers(QUERY_TOKEN);
    let closed = door.send(request(
        "POST",
        "/v1/query",
        &owned(&headers),
        &body_with_ticket(CLOSED_TICKET),
    ));
    assert_eq!(closed.status, StatusCode::BAD_REQUEST);
    let problem: serde_json::Value = serde_json::from_slice(&closed.body).unwrap();
    assert_eq!(problem["code"], "ACC_SES_TICKET_INVALID");
    let valid = door.send(request(
        "POST",
        "/v1/query",
        &owned(&headers),
        &body_with_ticket("valid-ticket"),
    ));
    assert_eq!(valid.status, StatusCode::OK);
    let document: serde_json::Value = serde_json::from_slice(&valid.body).unwrap();
    assert_eq!(document["rows"], serde_json::json!([[1], [2], [3]]));
}

#[test]
fn ses_2_7_a_ticket_is_not_an_access_token() {
    let door = Harness::start(Mode::Direct);
    let json = [("content-type", "application/json")];
    let without_token = door.send(request(
        "POST",
        "/v1/query",
        &json,
        &body_with_ticket("valid-ticket"),
    ));
    assert_eq!(without_token.status, StatusCode::UNAUTHORIZED);
    let problem: serde_json::Value = serde_json::from_slice(&without_token.body).unwrap();
    assert_eq!(problem["code"], "ACC_IDN_TOKEN_MISSING");
    let as_token = bearer("valid-ticket");
    let in_authorization = door.send(request(
        "POST",
        "/v1/query",
        &[("authorization", &as_token), json[0]],
        &body("json"),
    ));
    assert_eq!(in_authorization.status, StatusCode::UNAUTHORIZED);
    let problem: serde_json::Value = serde_json::from_slice(&in_authorization.body).unwrap();
    assert_eq!(problem["code"], "ACC_IDN_TOKEN_INVALID");
}

#[test]
fn ses_2_4_a_ticket_in_the_header_is_the_session_of_the_query() {
    let door = Harness::start(Mode::Direct);
    let headers = query_headers(QUERY_TOKEN);
    let mut all = owned(&headers);
    all.push(("accipiter-session", CLOSED_TICKET));
    let reply = door.send(request("POST", "/v1/query", &all, &body("json")));
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(problem["code"], "ACC_SES_TICKET_INVALID");
}
