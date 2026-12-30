//! An answer whose body streams: a task hands it chunk after chunk, and tells how it ended.
//!
//! The end counts the request with its outcome (OPS-5.4). When the client goes away, or takes
//! nothing for too long, the connection drops the body or tells so, and the task sees it
//! (REC-12.1, LIM-7.3). A stream whose task leaves it without an end is cut, so that no client
//! takes what it received for a whole answer (API-3.7).

mod queue;

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_contracts::documents::error::ErrorClass;
use axum::body::{Body, Bytes};
use axum::http::HeaderValue;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;

use crate::open_answer::SlowClient;
use crate::request_count::RequestCount;
use queue::{Queue, QueueBody};

/// The stream was cut after data left (API-3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cut;

impl fmt::Display for Cut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the answer broke off after data was sent")
    }
}

impl std::error::Error for Cut {}

/// The end of a streamed answer and the count of its request, whichever is known first; kept in
/// the response until its request is counted.
#[derive(Clone, Default)]
pub(crate) struct StreamEnd(Arc<Mutex<EndState>>);

#[derive(Default)]
struct EndState {
    count: Option<RequestCount>,
    ended: Option<Ended>,
}

/// How a stream ended.
#[derive(Clone, Copy)]
struct Ended {
    /// The class of its error, `None` when it ended well.
    class: Option<ErrorClass>,
}

impl StreamEnd {
    /// Counts the request with `count` once the stream ends.
    pub(crate) fn count(self, count: RequestCount) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ended) = state.ended {
            count.ended(ended.class);
        } else {
            state.count = Some(count);
        }
    }

    /// The stream ended: well, or with an error of `class`.
    fn tell(&self, class: Option<ErrorClass>) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.ended.get_or_insert(Ended { class });
        if let Some(count) = state.count.take() {
            count.ended(class);
        }
    }
}

/// The side of a streamed answer that its task holds.
pub struct AnswerStream {
    queue: Arc<Queue>,
    slow: SlowClient,
    end: StreamEnd,
    ended: bool,
}

impl AnswerStream {
    /// A stream, and the response of status 200 and media type `media_type` whose body it is.
    #[must_use]
    pub fn new(media_type: &'static str) -> (Self, Response) {
        let stream = Self {
            queue: Arc::default(),
            slow: SlowClient::default(),
            end: StreamEnd::default(),
            ended: false,
        };
        let body = Body::new(QueueBody::new(Arc::clone(&stream.queue)));
        let mut response = Response::new(body);
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(media_type));
        response.extensions_mut().insert(stream.slow.clone());
        response.extensions_mut().insert(stream.end.clone());
        (stream, response)
    }

    /// Hands over `chunk` after the others.
    pub fn push(&self, chunk: Bytes) {
        self.queue.push(chunk);
    }

    /// The bytes that wait for the client.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.queue.bytes()
    }

    /// Whether the client took every chunk.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Ends once the client took something, or went away, since the last call.
    pub async fn taken(&self) {
        self.queue.taken().await;
    }

    /// Whether the client went away.
    #[must_use]
    pub fn is_abandoned(&self) -> bool {
        self.queue.is_abandoned()
    }

    /// Ends once the client went away.
    pub async fn abandoned(&self) {
        while !self.is_abandoned() {
            self.taken().await;
        }
    }

    /// Whether the client took nothing for too long (LIM-7.3).
    #[must_use]
    pub fn is_slow(&self) -> bool {
        self.slow.is_told()
    }

    /// Ends once the client took nothing for too long (LIM-7.3).
    pub async fn slow(&self) {
        self.slow.told().await;
    }

    /// Ends the stream with its last chunk, whose answer is well or an error of `class`.
    pub fn end(mut self, last: Bytes, class: Option<ErrorClass>) {
        self.end_with(Ok(last), class);
    }

    /// Cuts the stream at once, whatever still waits, for an error of `class` (API-3.7).
    pub fn cut(mut self, class: ErrorClass) {
        self.end_with(Err(Cut), Some(class));
    }

    fn end_with(&mut self, last: Result<Bytes, Cut>, class: Option<ErrorClass>) {
        self.ended = true;
        self.end.tell(class);
        self.queue.end(last);
    }
}

impl Drop for AnswerStream {
    fn drop(&mut self) {
        if !self.ended {
            let class = if self.is_abandoned() {
                ErrorClass::Cancelled
            } else {
                ErrorClass::Internal
            };
            self.end_with(Err(Cut), Some(class));
        }
    }
}

#[cfg(test)]
mod tests;
