//! The streamed part of an `arrow` result, past the held margin (API-3.6, API-3.7).
//!
//! A task reads the rest of the result and hands each encoded batch to the body of the response,
//! through a queue that never holds more than the margin (LIM-7.1).
//! The end-of-stream marker follows only once the receipt is kept. If the result fails, the
//! receipt cannot be kept, or the stream ends without its receipt, the body fails instead: the
//! server then aborts the connection without the final chunk in HTTP/1.1, or resets the stream
//! in HTTP/2, and an Arrow reader sees an incomplete stream (API-3.7, API-3.8). When the client
//! goes away, the body is dropped, the task stops and drops the result stream, which cancels the
//! request (REC-12.1). When it takes nothing for too long, the connection tells so, and the
//! request is cancelled for it (LIM-7.3).

mod queue;

use std::fmt;
use std::sync::Arc;

use accipiter_contracts::common::ResultFormat;
use accipiter_core::{ResultItem, ResultStream};
use axum::body::{Body, Bytes};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;

use super::Delivered;
use crate::accept::media_type;
use crate::arrow_stream::ArrowEncoder;
use crate::open_answer::SlowClient;
use queue::{Queue, QueueBody};

/// The encoded bytes waiting for the client below which the next batch is asked for: half the
/// held margin, so that the memory of the main process stays bounded while a large result
/// streams (API-3.6).
const PENDING_BYTES: usize = super::HELD_MARGIN / 2;

/// The stream was cut after data left (API-3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cut;

impl fmt::Display for Cut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the result failed after data was sent")
    }
}

impl std::error::Error for Cut {}

/// The status 200 and a body that starts with `held` and continues with the rest of `stream`.
pub(super) fn respond(
    delivered: Delivered,
    stream: ResultStream,
    encoder: ArrowEncoder,
    held: Vec<Bytes>,
) -> Response {
    let queue = Arc::new(Queue::default());
    for chunk in held {
        queue.push(chunk);
    }
    let slow = SlowClient::default();
    let feed = Feed {
        delivered,
        stream,
        encoder,
        queue: Arc::clone(&queue),
        slow: slow.clone(),
    };
    tokio::spawn(feed.run());
    let mut response = Response::new(Body::new(QueueBody::new(queue)));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static(media_type(ResultFormat::Arrow)),
    );
    response.extensions_mut().insert(slow);
    response
}

/// What came next for a streamed result.
enum Next {
    /// An item of the result, or its end.
    Item(Option<ResultItem>),
    /// The client took something, or went away.
    Taken,
    /// The result failed, or its client takes nothing.
    Stopped,
}

/// The task that hands the rest of a result to the body of its response.
struct Feed {
    delivered: Delivered,
    stream: ResultStream,
    encoder: ArrowEncoder,
    queue: Arc<Queue>,
    /// Told by the connection when the client takes nothing.
    slow: SlowClient,
}

impl Feed {
    /// Hands every batch of the result to the body, then the end-of-stream marker once the
    /// receipt is kept; otherwise the cut.
    async fn run(mut self) {
        let last = loop {
            if self.queue.is_empty() {
                self.stream.all_taken();
            }
            match self.next().await {
                Next::Item(Some(ResultItem::Batch(batch))) => match self.encoder.batch(&batch) {
                    Ok(bytes) => self.queue.push(Bytes::from(bytes)),
                    Err(_) => break Err(Cut),
                },
                Next::Item(Some(ResultItem::Receipt(receipt))) => {
                    break self.last_bytes(&receipt).await;
                }
                Next::Taken if !self.queue.is_abandoned() => {}
                Next::Taken | Next::Stopped | Next::Item(Some(ResultItem::Error(_)) | None) => {
                    break Err(Cut);
                }
            }
        };
        if self.slow.is_told() {
            self.stream.cancel_slow_client();
        }
        self.queue.end(last);
    }

    /// What comes next: an item only while the queue has room for it.
    async fn next(&mut self) -> Next {
        let has_room = self.queue.bytes() < PENDING_BYTES;
        let taken = self.queue.taken();
        if has_room {
            tokio::select! {
                biased;
                () = self.slow.told() => Next::Stopped,
                () = taken => Next::Taken,
                item = self.stream.next_ahead() => Next::Item(item),
            }
        } else {
            tokio::select! {
                biased;
                () = self.slow.told() => Next::Stopped,
                () = self.stream.failed() => Next::Stopped,
                () = taken => Next::Taken,
            }
        }
    }

    /// The end-of-stream marker, once `receipt` is kept.
    async fn last_bytes(
        &mut self,
        receipt: &accipiter_contracts::SignedReceipt,
    ) -> Result<Bytes, Cut> {
        let (path, identity) = (&self.delivered.path, &self.delivered.identity);
        path.keep_receipt(self.stream.request_id(), identity, receipt)
            .await
            .map_err(|_| Cut)?;
        let end = self.encoder.finish(&self.stream.columns());
        end.map(Bytes::from).map_err(|_| Cut)
    }
}
