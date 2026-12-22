//! The payload of the session summary (RCP-6.8, RCP-6.8a, `contracts/session-summary.md`): the
//! session, the instant it is signed, what the session pinned, and one entry per kept receipt,
//! sorted by `delivered_at`, then by `receipt_id` in byte order. It names no person.

use accipiter_ports::{SessionSummaryFacts, UtcTimestamp};
use serde_json::{Map, Value, json};

use crate::error::ReceiptError;
use crate::time::{parse_rfc3339, utc_microseconds};
use crate::verification::CompactReceipt;

/// One entry of `receipts`, with the instant it is sorted by.
struct Entry {
    delivered: UtcTimestamp,
    receipt_id: String,
    value: Value,
}

/// The payload of the summary of `facts`, signed at `issued_at` (RCP-6.8a).
///
/// # Errors
///
/// [`ReceiptError::Internal`] when a receipt of `facts` is not a JWS whose payload has
/// `receipt_id`, `delivered_at` and `result.fingerprint`.
pub(crate) fn summary_payload(
    facts: &SessionSummaryFacts,
    issued_at: UtcTimestamp,
) -> Result<Value, ReceiptError> {
    let mut entries = facts
        .receipts
        .iter()
        .map(|receipt| entry(receipt.as_str()))
        .collect::<Result<Vec<Entry>, ReceiptError>>()?;
    entries.sort_by(|left, right| {
        (left.delivered, left.receipt_id.as_bytes())
            .cmp(&(right.delivered, right.receipt_id.as_bytes()))
    });
    let pinned = &facts.pinned;
    Ok(json!({
        "session_id": facts.session_id.as_str(),
        "issued_at": utc_microseconds(issued_at),
        "pinned": {
            "model": pinned.model,
            "manifest_id": pinned.manifest_id,
            "reference_time": pinned.reference_time,
            "time_zone": pinned.time_zone,
        },
        "receipts": entries.into_iter().map(|entry| entry.value).collect::<Vec<_>>(),
    }))
}

/// The entry of the receipt `compact`: its `receipt_id`, `delivered_at` and the fingerprint of
/// its result.
fn entry(compact: &str) -> Result<Entry, ReceiptError> {
    let payload = CompactReceipt::parse(compact)
        .and_then(|receipt| receipt.payload())
        .ok_or(ReceiptError::Internal)?;
    let text = |member: Option<&Value>| {
        member
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(ReceiptError::Internal)
    };
    let receipt_id = text(payload.get("receipt_id"))?;
    let delivered_at = text(payload.get("delivered_at"))?;
    let fingerprint = text(
        payload
            .get("result")
            .and_then(|result| result.get("fingerprint")),
    )?;
    let delivered = parse_rfc3339(&delivered_at).ok_or(ReceiptError::Internal)?;
    let mut value = Map::new();
    value.insert("receipt_id".to_owned(), Value::from(receipt_id.clone()));
    value.insert("delivered_at".to_owned(), Value::from(delivered_at));
    value.insert("fingerprint".to_owned(), Value::from(fingerprint));
    Ok(Entry {
        delivered,
        receipt_id,
        value: Value::Object(value),
    })
}
