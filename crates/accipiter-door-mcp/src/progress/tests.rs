use std::sync::atomic::{AtomicU64, Ordering};

use axum::body::to_bytes;
use axum::http::header::CONTENT_TYPE;
use serde_json::json;

use super::*;

/// A clock of whole seconds that the paused runtime of the tests moves.
#[derive(Default)]
struct SecondsClock(AtomicU64);

impl SecondsClock {
    /// Moves the clock to each second half a second before the runtime reaches it, so that no
    /// reading at a whole second depends on which of two timers is served first.
    async fn run(self: Arc<Self>) {
        tokio::time::sleep(Duration::from_millis(500)).await;
        loop {
            self.0.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

impl Clock for SecondsClock {
    fn now_utc(&self) -> accipiter_core::UtcTimestamp {
        accipiter_core::UtcTimestamp::from_unix_nanoseconds(0)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_origin(Duration::from_secs(self.0.load(Ordering::SeqCst)))
    }
}

/// The media type and the body of the answer to a call that takes `seconds`, of a request that
/// arrived `before` it, whose client asks for its progress if `told`.
fn answered(seconds: u64, before: u64, told: bool) -> (String, String) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(async {
        let clock = Arc::new(SecondsClock::default());
        tokio::spawn(Arc::clone(&clock).run());
        tokio::time::sleep(Duration::from_secs(before)).await;
        let progress = told.then(|| Progress {
            token: json!("t"),
            clock,
            arrived: MonotonicInstant::from_origin(Duration::ZERO),
        });
        let work = Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            ToolMessage {
                message: json!({"id": 7}),
                class: None,
            }
        });
        let response = delivered(work, progress, DroppedRequest::default()).await;
        let media_type = response.headers()[CONTENT_TYPE]
            .to_str()
            .unwrap()
            .to_owned();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (media_type, String::from_utf8(body.to_vec()).unwrap())
    })
}

/// The messages of a stream of events.
fn messages(body: &str) -> Vec<Value> {
    let events = body.split_terminator("\n\n");
    events
        .map(|event| event.strip_prefix("event: message\ndata: ").unwrap())
        .map(|data| serde_json::from_str(data).unwrap())
        .collect()
}

fn told(seconds: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/progress",
        "params": {"progress": seconds, "progressToken": "t"},
    })
}

// Covers: doors/mcp.md#33
#[test]
fn mcp_7_2_a_call_of_twelve_seconds_tells_its_progress_twice_and_then_answers() {
    let (media_type, body) = answered(12, 0, true);
    assert_eq!(media_type, EVENT_STREAM);
    assert_eq!(messages(&body), [told(5), told(10), json!({"id": 7})]);
}

#[test]
fn mcp_7_2_the_seconds_count_since_the_request_arrived() {
    let (_, body) = answered(4, 3, true);
    assert_eq!(messages(&body), [told(5), json!({"id": 7})]);
}

#[test]
fn mcp_7_2_without_a_notification_there_is_no_stream() {
    for (seconds, told) in [(4, true), (12, false)] {
        let (media_type, body) = answered(seconds, 0, told);
        assert_eq!(media_type, "application/json", "{seconds}");
        assert_eq!(body, r#"{"id":7}"#);
    }
}
