//! The content of the status object and of the cancellation mark of a request, as JSON.
//!
//! The status is `{"owner", "status", "queue_position", "error", "rows_sent", "bytes_sent",
//! "ended_at"}`: the digest of the owner, the `status` of API-6.1, its position in the queue or
//! `null`, its error document or `null`, the counts, and the instant it ended as a decimal number
//! of nanoseconds since the Unix epoch, or `null`. The mark is `{"by"}`, with `client`, `operator`
//! or `limit`.
//!
//! A request that waits in a queue is stored as `running` with its `queue_position`, which 0.8.0
//! reads as `running` (ADM-8.3), and read as `queued`. A status stored as `queued` is read too.

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    CancelledBy, RequestOutcome, RequestState, RequestStatus, StoreError, UtcTimestamp,
};
use serde_json::{Map, Value, json};

/// The content of the status `status` of a request whose owner has the digest `owner`.
pub(super) fn status_bytes(owner: &str, status: &RequestStatus) -> Result<Vec<u8>, StoreError> {
    let error = match status.state.error() {
        Some(document) => serde_json::to_value(document).map_err(|_| StoreError::Unavailable)?,
        None => Value::Null,
    };
    let ended_at = status.state.ended_at().map_or(Value::Null, |at| {
        Value::from(at.unix_nanoseconds().to_string())
    });
    let content = json!({
        "owner": owner,
        "status": stored_name(&status.state),
        "queue_position": status.state.queue_position(),
        "error": error,
        "rows_sent": status.rows_sent,
        "bytes_sent": status.bytes_sent,
        "ended_at": ended_at,
    });
    serde_json::to_vec(&content).map_err(|_| StoreError::Unavailable)
}

/// The `status` that `state` is stored with: one that 0.8.0 reads (ADM-8.3).
fn stored_name(state: &RequestState) -> &'static str {
    match state {
        RequestState::Queued { .. } => RequestState::Running.name(),
        other => other.name(),
    }
}

/// The digest of the owner and the status of the request `request_id`, from `bytes`.
pub(super) fn parse_status(
    bytes: &[u8],
    request_id: RequestId,
) -> Result<(String, RequestStatus), StoreError> {
    let content: Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|_| StoreError::Unavailable)?;
    let owner = text(&content, "owner")?.to_owned();
    let state = state(&content)?;
    let status = RequestStatus {
        request_id,
        state,
        rows_sent: count(&content, "rows_sent")?,
        bytes_sent: count(&content, "bytes_sent")?,
    };
    Ok((owner, status))
}

/// The content of a cancellation mark made by `by`.
pub(super) fn mark_bytes(by: CancelledBy) -> Vec<u8> {
    let name = match by {
        CancelledBy::Client => "client",
        CancelledBy::Operator => "operator",
        CancelledBy::Limit => "limit",
    };
    json!({ "by": name }).to_string().into_bytes()
}

/// Who made the cancellation mark `bytes`.
pub(super) fn parse_mark(bytes: &[u8]) -> Result<CancelledBy, StoreError> {
    let content: Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|_| StoreError::Unavailable)?;
    match text(&content, "by")? {
        "client" => Ok(CancelledBy::Client),
        "operator" => Ok(CancelledBy::Operator),
        "limit" => Ok(CancelledBy::Limit),
        _ => Err(StoreError::Unavailable),
    }
}

/// The stage of the request in `content`.
fn state(content: &Map<String, Value>) -> Result<RequestState, StoreError> {
    let name = text(content, "status")?;
    let has_position = content
        .get("queue_position")
        .is_some_and(|position| !position.is_null());
    if name == "queued" || (name == "running" && has_position) {
        let position = count(content, "queue_position")?;
        return Ok(RequestState::Queued { position });
    }
    if name == "running" {
        return Ok(RequestState::Running);
    }
    let outcome = match name {
        "succeeded" => RequestOutcome::Succeeded,
        "failed" => RequestOutcome::Failed(error(content)?),
        "cancelled" => RequestOutcome::Cancelled(error(content)?),
        _ => return Err(StoreError::Unavailable),
    };
    let at = content
        .get("ended_at")
        .and_then(Value::as_str)
        .and_then(|nanoseconds| nanoseconds.parse::<i128>().ok())
        .map(UtcTimestamp::from_unix_nanoseconds)
        .ok_or(StoreError::Unavailable)?;
    Ok(RequestState::Ended { outcome, at })
}

fn error(content: &Map<String, Value>) -> Result<Box<ErrorDocument>, StoreError> {
    let value = content.get("error").cloned().unwrap_or(Value::Null);
    serde_json::from_value(value)
        .map(Box::new)
        .map_err(|_| StoreError::Unavailable)
}

fn text<'a>(content: &'a Map<String, Value>, name: &str) -> Result<&'a str, StoreError> {
    content
        .get(name)
        .and_then(Value::as_str)
        .ok_or(StoreError::Unavailable)
}

fn count(content: &Map<String, Value>, name: &str) -> Result<u64, StoreError> {
    content
        .get(name)
        .and_then(Value::as_u64)
        .ok_or(StoreError::Unavailable)
}
