//! The cursor of a page (AUD-8.1a, AUD-8.2a): an opaque string naming the filters and the last
//! record delivered, so that pages neither repeat nor skip a record. It is the lower-case
//! hexadecimal of the canonical JSON `{"filter", "time", "chain_id", "seq"}`: built from the
//! request and the records only, never from the clock or randomness (ENG-4.2), so any replica
//! reads it.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditReadError, UtcTimestamp, parse_instant};

/// Where a record stands in the order of AUD-8.1a: `time`, then `chain_id`, then `seq`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Position {
    pub(crate) time: UtcTimestamp,
    pub(crate) chain_id: String,
    pub(crate) seq: u64,
}

/// The cursor after `last`, for the filters `filter`.
pub(crate) fn encode(
    filter: &Map<String, Value>,
    last: &Position,
) -> Result<String, AuditReadError> {
    let document = json!({
        "filter": filter,
        "time": last.time.rfc3339_microseconds(),
        "chain_id": last.chain_id,
        "seq": last.seq,
    });
    let canonical = canonical_json(&document).map_err(|_| AuditReadError::Internal)?;
    let mut text = String::with_capacity(canonical.len() * 2);
    for byte in canonical.bytes() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

/// The position `cursor` names, when it was given for the filters `filter`.
///
/// # Errors
///
/// [`AuditReadError::SearchInvalid`] for a cursor that does not read, or that was given for
/// other filters (AUD-8.1a).
pub(crate) fn decode(
    cursor: &str,
    filter: &Map<String, Value>,
) -> Result<Position, AuditReadError> {
    read(cursor, filter).ok_or(AuditReadError::SearchInvalid)
}

fn read(cursor: &str, filter: &Map<String, Value>) -> Option<Position> {
    let bytes = cursor.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let decoded = bytes
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    let document: Value = serde_json::from_slice(&decoded).ok()?;
    (document.get("filter")?.as_object()? == filter).then_some(())?;
    Some(Position {
        time: parse_instant(document.get("time")?.as_str()?)?,
        chain_id: document.get("chain_id")?.as_str()?.to_owned(),
        seq: document.get("seq")?.as_u64()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_1a_a_cursor_reads_back_only_for_its_filters() {
        let mut filter = Map::new();
        filter.insert("kind".to_owned(), json!("request"));
        let last = Position {
            time: UtcTimestamp::from_unix_nanoseconds(1_000),
            chain_id: "c".to_owned(),
            seq: 4,
        };
        let cursor = encode(&filter, &last).unwrap();
        assert_eq!(encode(&filter, &last).unwrap(), cursor);
        assert_eq!(decode(&cursor, &filter), Ok(last));
        let mut other = filter.clone();
        other.insert("kind".to_owned(), json!("admin"));
        assert_eq!(decode(&cursor, &other), Err(AuditReadError::SearchInvalid));
        assert_eq!(decode("zz", &filter), Err(AuditReadError::SearchInvalid));
        assert_eq!(decode("abc", &filter), Err(AuditReadError::SearchInvalid));
    }
}
