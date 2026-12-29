//! The delivery of a tool, and its progress: a stream of events that begins when the call has
//! taken five seconds, tells every five seconds how long it has been, and ends with the answer
//! (MCP-7.2).
//!
//! The stream runs the call itself, so dropping it, as the server does when the client closes the
//! connection, drops the call and cancels its query (MCP-7.3).

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use accipiter_core::{Clock, MonotonicInstant};
use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;
use hyper::body::Frame;
use serde_json::{Value, json};
use tokio::time::{Sleep, sleep, timeout};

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
/// tells it and is still running at the first notification.
pub(crate) async fn delivered(mut work: Work, progress: Option<Progress>) -> Response {
    let Some(progress) = progress else {
        return work.await.response();
    };
    if let Ok(message) = timeout(progress.until_next(), &mut work).await {
        return message.response();
    }
    let first = event(&progress.notification());
    let next = Box::pin(sleep(progress.until_next()));
    let events = Events {
        first: Some(first),
        work: Some(work),
        progress,
        next,
    };
    let mut response = Response::new(Body::new(events));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(EVENT_STREAM));
    headers.insert(ACCEL_BUFFERING, HeaderValue::from_static("no"));
    response
}

/// The event that carries `message`.
fn event(message: &Value) -> Bytes {
    Bytes::from(format!("event: message\ndata: {message}\n\n"))
}

/// The stream of a call that runs.
struct Events {
    /// The notification with which it begins, until it is sent.
    first: Option<Bytes>,
    /// The call, until it answers.
    work: Option<Work>,
    progress: Progress,
    /// The time of the next notification.
    next: Pin<Box<Sleep>>,
}

impl HttpBody for Events {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let events = &mut *self;
        if let Some(first) = events.first.take() {
            return Poll::Ready(Some(Ok(Frame::data(first))));
        }
        let Some(work) = &mut events.work else {
            return Poll::Ready(None);
        };
        if let Poll::Ready(answered) = work.as_mut().poll(context) {
            events.work = None;
            return Poll::Ready(Some(Ok(Frame::data(event(&answered.message)))));
        }
        if events.next.as_mut().poll(context).is_pending() {
            return Poll::Pending;
        }
        events.next = Box::pin(sleep(events.progress.until_next()));
        let notification = events.progress.notification();
        Poll::Ready(Some(Ok(Frame::data(event(&notification)))))
    }

    fn is_end_stream(&self) -> bool {
        self.work.is_none()
    }
}

#[cfg(test)]
mod tests;
