//! The delivery of a result over HTTP: `json` built whole, `arrow` held up to a margin and then
//! streamed, and the cut of a stream that fails after data left (API-3.4 to API-3.9, API-4).
//!
//! Every body goes with the identity encoding: in 0.3.0 no compression crate is approved and
//! `Accept-Encoding` is ignored (API-3.4). Dropping the result stream cancels the request in the
//! core, so a client that closes its connection cancels the query (REC-12.1, API-6.3).

mod streamed;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_core::{Identity, QueryPath, ResultItem, ResultStream};
use accipiter_functions::result_document;
use accipiter_http::responses::{document_response, problem_of, with_body};
use axum::body::Bytes;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Map;

use crate::accept::media_type;
use crate::arrow_stream::ArrowEncoder;
use crate::jobs::accepted;

/// What the delivery of one result needs besides its stream.
pub(crate) struct Delivered {
    /// The data request path, which keeps the receipt of the result (RCP-5.1).
    pub(crate) path: Arc<QueryPath>,
    /// The caller, who owns the receipt.
    pub(crate) identity: Identity,
    /// The format of the result.
    pub(crate) format: ResultFormat,
    /// The limit of a request for the values of a field, whose `json` document states whether
    /// there may be more (DIS-5.3a).
    pub(crate) values_limit: Option<u32>,
    /// The bytes of an `arrow` result held before the first one is sent (API-3.5).
    pub(crate) held_bytes: usize,
}

/// The response that delivers `stream`.
pub(crate) async fn deliver(delivered: Delivered, stream: ResultStream) -> Response {
    match delivered.format {
        ResultFormat::Json => json(delivered, stream).await,
        ResultFormat::Arrow => arrow(delivered, stream).await,
    }
}

/// The `accipiter.result` document, with the receipt in its field `receipt` (API-3.9, API-4.1),
/// or the problem of the error that ended the result. The receipt is kept once the document is
/// built and before it is sent: when the store does not keep it, the answer is that error, with
/// no result (API-4.1).
async fn json(delivered: Delivered, mut stream: ResultStream) -> Response {
    let request_id = stream.request_id();
    let mut batches = Vec::new();
    loop {
        match stream.next().await {
            Some(ResultItem::Batch(batch)) => batches.push(batch),
            Some(ResultItem::Receipt(receipt)) => {
                let columns = stream.columns();
                let limit = delivered.values_limit;
                let document = result_document(request_id, &columns, &batches, &receipt, limit);
                let Ok(body) = document else {
                    return problem_of(ErrorCode::Internal, request_id, Map::new());
                };
                let kept = delivered
                    .path
                    .keep_receipt(request_id, &delivered.identity, &receipt)
                    .await;
                return match kept {
                    Ok(()) => with_body(StatusCode::OK, media_type(ResultFormat::Json), body),
                    Err(document) => document_response(&document),
                };
            }
            Some(ResultItem::Error(document)) => return document_response(&document),
            Some(ResultItem::Moved(job)) => return accepted(&job),
            None => return problem_of(ErrorCode::Internal, request_id, Map::new()),
        }
    }
}

/// The Arrow IPC stream. Up to the margin `held_bytes` it is held: a result that ends within the
/// margin is one complete response, and one that fails within it a clean problem with its status
/// (API-3.5). Past the margin, the rest streams with status 200 (API-3.6). The end-of-stream
/// marker is written only once the receipt is kept (API-4.2, API-4.4). A query that becomes a job
/// before its first byte leaves answers that job (JOB-4.3a).
async fn arrow(delivered: Delivered, mut stream: ResultStream) -> Response {
    let request_id = stream.request_id();
    let mut encoder = ArrowEncoder::new();
    let mut held: Vec<Bytes> = Vec::new();
    let mut held_bytes = 0_usize;
    loop {
        match stream.next().await {
            Some(ResultItem::Batch(batch)) => {
                let Ok(bytes) = encoder.batch(&batch) else {
                    return problem_of(ErrorCode::Internal, request_id, Map::new());
                };
                held_bytes = held_bytes.saturating_add(bytes.len());
                held.push(Bytes::from(bytes));
                if held_bytes > delivered.held_bytes && stream.leave() {
                    return streamed::respond(delivered, stream, encoder, held);
                }
            }
            Some(ResultItem::Receipt(receipt)) => {
                let kept = delivered
                    .path
                    .keep_receipt(request_id, &delivered.identity, &receipt)
                    .await;
                if let Err(document) = kept {
                    return document_response(&document);
                }
                let Ok(end) = encoder.finish(&stream.columns()) else {
                    return problem_of(ErrorCode::Internal, request_id, Map::new());
                };
                held.push(Bytes::from(end));
                let body = held.concat();
                return with_body(StatusCode::OK, media_type(ResultFormat::Arrow), body);
            }
            Some(ResultItem::Error(document)) => return document_response(&document),
            Some(ResultItem::Moved(job)) => return accepted(&job),
            None => return problem_of(ErrorCode::Internal, request_id, Map::new()),
        }
    }
}
