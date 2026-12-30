//! The delivery of a tool, and its progress: a stream of events that begins when the call has
//! taken five seconds, tells every five seconds how long it has been, and ends with the answer
//! (MCP-7.2).
//!
//! A task runs the call while its answer streams, so that the call goes on whether its client takes
//! the events or not. When the client closes the connection, the task drops the call, which cancels
//! its query (MCP-7.3); when it takes nothing for too long, too, for that reason (LIM-7.3).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::documents::error::ErrorClass;
use accipiter_core::{Clock, DroppedRequest, MonotonicInstant};
use accipiter_http::{AnswerStream, spawn_in_request};
use axum::body::Bytes;
use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::results::ToolMessage;

/// The media type of a stream of events.
pub(crate) const EVENT_STREAM: &str = "text/event-stream";

/// The time between two notifications (MCP-7.2).
const PERIOD: Duration = Duration::from_secs(5);

/// The header that asks a proxy not to hold the events (MCP-7.2).
const ACCEL_BUFFERING: HeaderName = HeaderName::from_static("x-accel-buffering");

/// A call that runs, up to its message.
pub(crate) type Work = Pin<Box<dyn Future<Output = ToolMessage> + Send>>;

/// How a call tells its progress.
pub(crate) struct Progress {
    /// The `progressToken` of its client.
    pub(crate) token: Value,
    /// The clock that measures it.
    pub(crate) clock: Arc<dyn Clock>,
    /// The reading of the monotonic clock when the request arrived.
    pub(crate) arrived: MonotonicInstant,
}

impl Progress {
    /// How long the request has been in the door.
    fn elapsed(&self) -> Duration {
        self.clock.now_monotonic().duration_since(self.arrived)
    }

    /// How long is left until the next notification.
    fn until_next(&self) -> Duration {
        let period = PERIOD.as_nanos();
        let passed = self.elapsed().as_nanos() % period;
        let left = u64::try_from(period.saturating_sub(passed));
        left.map_or(PERIOD, Duration::from_nanos)
    }

    /// The notification of now: the whole seconds since the request arrived.
    fn notification(&self) -> Value {
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/progress",
            "params": {"progress": self.elapsed().as_secs(), "progressToken": self.token},
        })
    }
}

/// The answer that delivers `work`: one JSON message, or a stream with its `progress` when the call
/// tells it and is still running at the first notification. `dropped` learns why the call is
/// dropped before its end.
pub(crate) async fn delivered(
    mut work: Work,
    progress: Option<Progress>,
    dropped: DroppedRequest,
) -> Response {
    let Some(progress) = progress else {
        return work.await.response();
    };
    if let Ok(message) = timeout(progress.until_next(), &mut work).await {
        return message.response();
    }
    let (stream, mut response) = AnswerStream::new(EVENT_STREAM);
    stream.push(event(&progress.notification()));
    let running = Running {
        work,
        progress,
        dropped,
        stream,
    };
    spawn_in_request(running.run());
    let headers = response.headers_mut();
    headers.insert(ACCEL_BUFFERING, HeaderValue::from_static("no"));
    response
}

/// The event that carries `message`.
fn event(message: &Value) -> Bytes {
    Bytes::from(format!("event: message\ndata: {message}\n\n"))
}

/// The task of a call that runs while its answer streams.
struct Running {
    work: Work,
    progress: Progress,
    dropped: DroppedRequest,
    stream: AnswerStream,
}

/// What came next for a call that runs.
enum Next {
    /// Its answer.
    Answered(ToolMessage),
    /// The time of a notification.
    Period,
    /// Its client went away, or takes nothing.
    Stopped,
}

impl Running {
    /// Tells the progress of the call until it answers, and then its answer. The call goes on
    /// whatever its client takes, so its own time limit holds (LIM-7.3).
    async fn run(mut self) {
        loop {
            match self.next().await {
                Next::Answered(answered) => {
                    let last = event(&answered.message);
                    return self.stream.end(last, answered.class);
                }
                // One notification at most waits for a client that does not take it.
                Next::Period if self.stream.waiting() == 0 => {
                    self.stream.push(event(&self.progress.notification()));
                }
                Next::Period => {}
                Next::Stopped => return self.stop(),
            }
        }
    }

    async fn next(&mut self) -> Next {
        tokio::select! {
            biased;
            () = self.stream.slow() => Next::Stopped,
            () = self.stream.abandoned() => Next::Stopped,
            answered = &mut self.work => Next::Answered(answered),
            () = sleep(self.progress.until_next()) => Next::Period,
        }
    }

    /// Drops the call, which cancels its query: for the limit when its client takes nothing
    /// (LIM-7.3), and otherwise for the client, which went away (MCP-7.3).
    fn stop(self) {
        if self.stream.is_slow() {
            self.dropped.for_slow_client();
        }
        drop(self.work);
        self.stream.cut(ErrorClass::Cancelled);
    }
}

#[cfg(test)]
mod tests;
