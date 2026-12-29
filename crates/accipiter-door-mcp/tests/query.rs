//! The tool `query`: its rows within the limits of the door, its result over them, its progress and
//! its cancellation (MCP-4.3, MCP-4.4, MCP-7).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::{Body, HttpBody as _};
use common::*;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

#[cfg(test)]
fn question() -> Value {
    json!({"sql": "SELECT n FROM orders"})
}

/// The document of the result of a query whose rows are `behavior`.
#[cfg(test)]
async fn result(door: &Running, behavior: Behavior) -> Value {
    door.data.set(behavior);
    let result = door.call("query", question()).await;
    assert_eq!(result.get("isError"), None, "{result}");
    let schema = door.tool("query").await["outputSchema"].clone();
    conforms::check(&schema, &result["structuredContent"], "query");
    result["structuredContent"].clone()
}

// Covers: doors/mcp.md#11
#[test]
fn mcp_4_3_a_small_result_has_its_rows_and_its_receipt() {
    with_door(async |door| {
        let document = result(&door, Behavior::Many { count: 4, rows: 25 }).await;
        assert_eq!(document["inline"], true);
        assert_eq!(document["row_count"], 100);
        assert_eq!(document["rows"].as_array().unwrap().len(), 100);
        assert_eq!(document["columns"][0]["name"], "n");
        assert_eq!(document["result_ref"], Value::Null);
        let request_id = document["request_id"].as_str().unwrap();
        let receipt = format!("receipt.{request_id}.fp-100-100");
        assert_eq!(document["receipt"], json!(receipt));
        // The receipt is kept, for the tool that gives it back.
        let kept = door.call("get_receipt", json!({"request_id": request_id}));
        assert_eq!(kept.await["structuredContent"], json!({"receipt": receipt}));
    });
}

// Covers: doors/mcp.md#12
#[test]
fn mcp_4_4_a_large_result_is_read_to_its_end_and_has_no_row() {
    with_door(async |door| {
        for (count, rows) in [(20, 1_000), (1, 501), (501, 1)] {
            let document = result(&door, Behavior::Many { count, rows }).await;
            let total = count * rows;
            assert_eq!(document["inline"], false);
            assert_eq!(document["rows"], Value::Null);
            assert_eq!(document["row_count"], total);
            assert_eq!(document["columns"][0]["name"], "n");
            let receipt = document["receipt"].as_str().unwrap();
            assert!(
                receipt.ends_with(&format!(".fp-{total}-{total}")),
                "{receipt}"
            );
        }
        let document = result(
            &door,
            Behavior::Many {
                count: 1,
                rows: 500,
            },
        )
        .await;
        assert_eq!(document["inline"], true);
    });
}

#[test]
fn mcp_7_2_a_short_query_answers_one_json_message_even_with_a_token() {
    with_door(async |door| {
        let ask = Ask::call("query", question()).with_meta("progressToken", Some(json!("t")));
        let reply = door.ask(&ask).await;
        assert_eq!(reply.header("content-type"), Some("application/json"));
        assert_eq!(reply.json()["result"]["structuredContent"]["row_count"], 3);
    });
}

/// Waits until the executor saw the cancellation of its query.
#[cfg(test)]
async fn until_cancelled(door: &Running) {
    let cancelled = async {
        while !door.data.executor.cancelled.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let patience = Duration::from_secs(20);
    tokio::time::timeout(patience, cancelled).await.unwrap();
}

/// A connection to `door` that keeps itself, and how to close it.
#[cfg(test)]
async fn connected(
    door: &Running,
) -> (
    hyper::client::conn::http1::SendRequest<String>,
    tokio::task::JoinHandle<()>,
) {
    let stream = TcpStream::connect(door.address).await.unwrap();
    let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let open = tokio::spawn(async move {
        let _ = connection.await;
    });
    (sender, open)
}

// Covers: doors/mcp.md#19
#[test]
fn mcp_7_3_closing_the_connection_cancels_the_query() {
    with_door(async |door| {
        door.data.set(Behavior::UntilCancelled);
        let (mut sender, open) = connected(&door).await;
        let asked = sender.send_request(Ask::call("query", question()).request());
        let asked = tokio::spawn(asked);
        while door.data.executor.executions.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!door.data.executor.cancelled.load(Ordering::SeqCst));
        open.abort();
        until_cancelled(&door).await;
        assert!(asked.await.unwrap().is_err());
    });
}

#[test]
fn mcp_7_2_mcp_7_3_a_long_query_streams_its_progress_until_its_client_leaves() {
    with_door(async |door| {
        door.data.set(Behavior::UntilCancelled);
        let (mut sender, open) = connected(&door).await;
        let ask = Ask::call("query", question()).with_meta("progressToken", Some(json!(9)));
        let ask = ask.with_header("accept", "application/json, text/event-stream");
        let response = sender.send_request(ask.request()).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        assert_eq!(response.headers()["x-accel-buffering"], "no");
        let mut body = Body::new(response.into_body());
        let frame =
            std::future::poll_fn(|context| std::pin::Pin::new(&mut body).poll_frame(context));
        let first = frame.await.unwrap().unwrap().into_data().unwrap();
        let first = String::from_utf8(first.to_vec()).unwrap();
        assert!(first.starts_with("event: message\ndata: {"), "{first}");
        assert!(first.contains(r#""progressToken":9"#), "{first}");
        assert!(!door.data.executor.cancelled.load(Ordering::SeqCst));
        open.abort();
        until_cancelled(&door).await;
    });
}
