//! The streamed part of an `arrow` result or of a file, past the held margin (API-3.6, API-3.7).
//!
//! A task reads the rest of the result and hands each encoded batch to the body of the response,
//! through a stream that never holds more than the margin (LIM-7.1).
//! The end-of-stream marker follows only once the receipt is kept. If the result fails, the
//! receipt cannot be kept, or the stream ends without its receipt, the body fails instead: the
//! server then aborts the connection without the final chunk in HTTP/1.1, or resets the stream
//! in HTTP/2, and an Arrow reader sees an incomplete stream (API-3.7, API-3.8). When the client
//! goes away, the body is dropped, the task stops and drops the result stream, which cancels the
//! request (REC-12.1). When it takes nothing for too long, the connection tells so, and the
//! request is cancelled for it (LIM-7.3).

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::documents::error::ErrorClass;
use accipiter_core::{ResultItem, ResultStream};
use accipiter_http::{AnswerStream, spawn_in_request};
use axum::body::Bytes;
use axum::response::Response;

use super::{Delivered, Encoder};
use crate::accept::collected_media_type;

/// The status 200 and a body that starts with `held` and continues with the rest of `stream`.
pub(super) fn respond(
    delivered: Delivered,
    stream: ResultStream,
    encoder: Encoder,
    held: Vec<Bytes>,
) -> Response {
    let (answer, response) = AnswerStream::new(collected_media_type(delivered.delivers));
    for chunk in held {
        answer.push(chunk);
    }
    let feed = Feed {
        delivered,
        stream,
        encoder,
        answer,
    };
    spawn_in_request(feed.run());
    response
}

/// What came next for a streamed result.
enum Next {
    /// An item of the result, or its end.
    Item(Option<ResultItem>),
    /// The client took something, or went away.
    Taken,
    /// The result failed with an error of this class, or its client takes nothing.
    Stopped(ErrorClass),
}

/// The task that hands the rest of a result to the body of its response.
struct Feed {
    delivered: Delivered,
    stream: ResultStream,
    encoder: Encoder,
    answer: AnswerStream,
}

impl Feed {
    /// Hands every batch of the result to the body, then the end-of-stream marker once the
    /// receipt is kept; otherwise the cut, with the class of what broke the result (OPS-5.4).
    async fn run(mut self) {
        let last = loop {
            if self.answer.is_empty() {
                self.stream.all_taken();
            }
            match self.next().await {
                Next::Item(Some(ResultItem::Batch(batch))) => match self.encoder.batch(&batch) {
                    Ok(bytes) => self.answer.push(Bytes::from(bytes)),
                    Err(_) => break Err(ErrorClass::Internal),
                },
                Next::Item(Some(ResultItem::Bytes(bytes))) => self.answer.push(Bytes::from(bytes)),
                Next::Item(Some(ResultItem::Receipt(receipt))) => {
                    break self.last_bytes(&receipt).await;
                }
                Next::Item(Some(ResultItem::Error(document))) => break Err(document.class),
                // A query whose first byte left never becomes a job (JOB-4.3a).
                Next::Item(None | Some(ResultItem::Moved(_))) => break Err(ErrorClass::Internal),
                Next::Taken if !self.answer.is_abandoned() => {}
                Next::Taken => break Err(ErrorClass::Cancelled),
                Next::Stopped(class) => break Err(class),
            }
        };
        if self.answer.is_slow() {
            self.stream.cancel_slow_client();
        }
        match last {
            Ok(end) => self.answer.end(end, None),
            Err(class) => self.answer.cut(class),
        }
    }

    /// What comes next: an item only while the queue has room for it, while less than half the
    /// held margin waits for the client, so that the memory of the main process stays bounded while
    /// a large result streams (API-3.6).
    async fn next(&mut self) -> Next {
        let has_room = self.answer.waiting() < self.delivered.held_bytes / 2;
        if has_room {
            tokio::select! {
                biased;
                () = self.answer.slow() => Next::Stopped(ErrorClass::Cancelled),
                () = self.answer.taken() => Next::Taken,
                item = self.stream.next_ahead() => Next::Item(item),
            }
        } else {
            tokio::select! {
                biased;
                () = self.answer.slow() => Next::Stopped(ErrorClass::Cancelled),
                document = self.stream.failed() => Next::Stopped(document.class),
                () = self.answer.taken() => Next::Taken,
            }
        }
    }

    /// The end-of-stream marker, once `receipt` is kept, or the class of what failed.
    async fn last_bytes(&mut self, receipt: &SignedReceipt) -> Result<Bytes, ErrorClass> {
        let (path, identity) = (&self.delivered.path, &self.delivered.identity);
        path.keep_receipt(self.stream.request_id(), identity, receipt)
            .await
            .map_err(|document| document.class)?;
        let end = self.encoder.finish(&self.stream.columns());
        end.map(Bytes::from).map_err(|_| ErrorClass::Internal)
    }
}
