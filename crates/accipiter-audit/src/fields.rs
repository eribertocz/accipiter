//! The members of a stored record that reading, verification and expiry look at (AUD-3.5).

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_ports::{UtcDay, UtcTimestamp, parse_instant};

/// The `chain_id` of `record`.
pub(crate) fn chain_id(record: &Map<String, Value>) -> Option<&str> {
    record.get("chain_id")?.as_str()
}

/// The `seq` of `record`.
pub(crate) fn seq(record: &Map<String, Value>) -> Option<u64> {
    record.get("seq")?.as_u64()
}

/// The `hash` of `record`, as stored.
pub(crate) fn hash(record: &Map<String, Value>) -> Option<&str> {
    record.get("hash")?.as_str()
}

/// The instant of `record`.
pub(crate) fn time(record: &Map<String, Value>) -> Option<UtcTimestamp> {
    parse_instant(record.get("time")?.as_str()?)
}

/// The UTC day of `record`: its period (AUD-5.1, AUD-9.7).
pub(crate) fn day(record: &Map<String, Value>) -> Option<UtcDay> {
    time(record).map(UtcDay::of)
}

/// The text member `name` of the object member `object` of `record`.
pub(crate) fn nested<'a>(
    record: &'a Map<String, Value>,
    object: &str,
    name: &str,
) -> Option<&'a Value> {
    record.get(object)?.get(name)
}

/// Whether `record` is the final record of its chain: the `system` record `shutdown` (AUD-6.4).
pub(crate) fn is_final(record: &Map<String, Value>) -> bool {
    record.get("kind").and_then(Value::as_str) == Some("system")
        && nested(record, "asked", "action").and_then(Value::as_str) == Some("shutdown")
}

/// Whether `record` is an end record of kind `request` (AUD-8.2a, AUD-8.5a).
pub(crate) fn is_request_end(record: &Map<String, Value>) -> bool {
    record.get("kind").and_then(Value::as_str) == Some("request")
        && record.get("phase").and_then(Value::as_str) == Some("end")
}

/// Whether `record` is a start record of kind `request` (AUD-3.2).
pub(crate) fn is_request_start(record: &Map<String, Value>) -> bool {
    record.get("kind").and_then(Value::as_str) == Some("request")
        && record.get("phase").and_then(Value::as_str) == Some("start")
}

/// The `request_id` of `record`.
pub(crate) fn request_id(record: &Map<String, Value>) -> Option<RequestId> {
    RequestId::parse(record.get("request_id")?.as_str()?).ok()
}
