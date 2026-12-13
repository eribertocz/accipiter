//! The streamed part of an `arrow` result, past the held margin (API-3.6, API-3.7).
//!
//! A task reads the rest of the result and hands each encoded batch to the body of the response.
//! The end-of-stream marker follows only once the receipt is kept. If the result fails, the
//! receipt cannot be kept, or the stream ends without its receipt, the body fails instead: the
//! server then aborts the connection without the final chunk in HTTP/1.1, or resets the stream
//! in HTTP/2, and an Arrow reader sees an incomplete stream (API-3.7, API-3.8). When the client
//! goes away, the body is dropped, the task stops and drops the result stream, which cancels the
//! request (REC-12.1).

use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use accipiter_contracts::common::ResultFormat;
use accipiter_core::{ResultItem, ResultStream};
use axum::body::{Body, Bytes, HttpBody};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use hyper::body::Frame;
use tokio::sync::mpsc;

use super::Delivered;
use crate::accept::media_type;
use crate::arrow_stream::ArrowEncoder;

/// The encoded batches waiting for the client: a few, so that the memory of the main process
/// stays bounded while a large result streams (API-3.6).
const PENDING_CHUNKS: usize = 4;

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
    held: Vec<u8>,
) -> Response {
    let (chunks, receiver) = mpsc::channel(PENDING_CHUNKS);
    tokio::spawn(feed(delivered, stream, encoder, held, chunks));
    let mut response = Response::new(Body::new(ChunkBody { receiver }));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static(media_type(ResultFormat::Arrow)),
    );
    response
}

/// Sends `held`, then every batch of `stream`, then the end-of-stream marker once the receipt
/// is kept; otherwise the cut.
async fn feed(
    delivered: Delivered,
    mut stream: ResultStream,
    mut encoder: ArrowEncoder,
    held: Vec<u8>,
    chunks: mpsc::Sender<Result<Bytes, Cut>>,
) {
    if chunks.send(Ok(Bytes::from(held))).await.is_err() {
        return;
    }
    let request_id = stream.request_id();
    let last = loop {
        match stream.next().await {
            Some(ResultItem::Batch(batch)) => match encoder.batch(&batch) {
                Ok(bytes) => {
                    if chunks.send(Ok(Bytes::from(bytes))).await.is_err() {
                        return;
                    }
                }
                Err(_) => break Err(Cut),
            },
            Some(ResultItem::Receipt(receipt)) => {
                let kept = delivered
                    .path
                    .keep_receipt(request_id, &delivered.identity, &receipt)
                    .await;
                break match kept {
                    Ok(()) => encoder
                        .finish(&stream.columns())
                        .map(Bytes::from)
                        .map_err(|_| Cut),
                    Err(_) => Err(Cut),
                };
            }
            Some(ResultItem::Error(_)) | None => break Err(Cut),
        }
    };
    let _ = chunks.send(last).await;
}

/// The body of a streamed result: each chunk as it comes, and an error for the cut.
struct ChunkBody {
    receiver: mpsc::Receiver<Result<Bytes, Cut>>,
}

impl HttpBody for ChunkBody {
    type Data = Bytes;
    type Error = Cut;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Cut>>> {
        self.receiver
            .poll_recv(context)
            .map(|chunk| chunk.map(|chunk| chunk.map(Frame::data)))
    }
}
