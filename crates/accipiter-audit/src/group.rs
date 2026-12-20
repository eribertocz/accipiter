//! The object of a group (AUD-6.5): the canonical array of its records, keyed by its first
//! sequence number. An object of 0.3.0 or 0.4.0, a single record, is read as a group of one.

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditError, ObjectKey, UtcTimestamp};

use crate::chain::{self, Position};

/// A group ready to be written: its key, its canonical bytes, the hash of each record in order,
/// and the position after its last record.
#[derive(Debug)]
pub(crate) struct SealedGroup {
    pub(crate) key: ObjectKey,
    pub(crate) bytes: Vec<u8>,
    pub(crate) hashes: Vec<String>,
    pub(crate) next: Position,
}

/// Completes `bodies` into consecutive records of `chain_id` from `start`, in their order, at
/// the instant `now`, and writes them as one canonical array (AUD-6.3, AUD-6.5).
pub(crate) fn seal(
    bodies: Vec<Map<String, Value>>,
    chain_id: &RequestId,
    start: &Position,
    now: UtcTimestamp,
) -> Result<SealedGroup, AuditError> {
    let mut position = start.clone();
    let mut records = Vec::with_capacity(bodies.len());
    let mut hashes = Vec::with_capacity(bodies.len());
    for body in bodies {
        let (record, hash) = chain::complete(body, chain_id, &position, now)?;
        position = position.after(hash.clone());
        records.push(Value::Object(record));
        hashes.push(hash);
    }
    let canonical = canonical_json(&Value::Array(records)).map_err(|_| AuditError::Internal)?;
    Ok(SealedGroup {
        key: chain::record_key(chain_id, start.seq)?,
        bytes: canonical.into_bytes(),
        hashes,
        next: position,
    })
}

/// The records of an object: the records of an array, or a single record as a group of one.
/// `None` when it is neither, or an empty array.
pub(crate) fn records_of(bytes: &[u8]) -> Option<Vec<Map<String, Value>>> {
    match serde_json::from_slice::<Value>(bytes).ok()? {
        Value::Object(record) => Some(vec![record]),
        Value::Array(values) if !values.is_empty() => values
            .into_iter()
            .map(|value| match value {
                Value::Object(record) => Some(record),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The position after `records` when they are consecutive records of `chain_id` from `start`,
/// each with its own hash. `None` for anything else.
pub(crate) fn follow_all(
    records: &[Map<String, Value>],
    chain_id: &RequestId,
    start: &Position,
) -> Option<Position> {
    records.iter().try_fold(start.clone(), |position, record| {
        chain::follow(record, chain_id, &position)
    })
}

/// The position after the group in `bytes`, when an earlier attempt of `chain_id` wrote it at
/// `start` before its confirmation was lost (AUD-6.5). `None` for anything else, which is never
/// overwritten (AUD-1.3).
pub(crate) fn earlier_attempt(
    bytes: &[u8],
    chain_id: &RequestId,
    start: &Position,
) -> Option<Position> {
    follow_all(&records_of(bytes)?, chain_id, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_id() -> RequestId {
        RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap()
    }

    fn sealed(count: usize) -> SealedGroup {
        let bodies = (0..count).map(|_| Map::new()).collect();
        seal(
            bodies,
            &chain_id(),
            &Position::first(),
            UtcTimestamp::from_unix_nanoseconds(0),
        )
        .unwrap()
    }

    #[test]
    fn aud_6_5_a_group_is_the_canonical_array_of_its_records_at_its_first_seq() {
        let group = sealed(3);
        assert!(group.key.as_str().ends_with("/00000000000000000001.json"));
        let records = records_of(&group.bytes).unwrap();
        assert_eq!(records.len(), 3);
        let text = String::from_utf8(group.bytes.clone()).unwrap();
        let canonical = canonical_json(&serde_json::from_str::<Value>(&text).unwrap()).unwrap();
        assert_eq!(text, canonical);
        assert_eq!(group.next.seq.get(), 4);
        assert_eq!(
            group.next.prev_hash.as_deref(),
            Some(group.hashes[2].as_str())
        );
        assert_eq!(records[1]["prev_hash"], group.hashes[0].as_str());
        assert_eq!(
            earlier_attempt(&group.bytes, &chain_id(), &Position::first()),
            Some(group.next)
        );
    }

    #[test]
    fn aud_6_5_a_single_record_is_read_as_a_group_of_one() {
        let group = sealed(1);
        let records = records_of(&group.bytes).unwrap();
        let single = canonical_json(&Value::Object(records[0].clone())).unwrap();
        assert_eq!(records_of(single.as_bytes()).unwrap(), records);
        assert_eq!(
            earlier_attempt(single.as_bytes(), &chain_id(), &Position::first()),
            Some(group.next)
        );
    }

    #[test]
    fn aud_6_5_anything_else_is_not_an_earlier_attempt() {
        let group = sealed(2);
        let after = group.next.clone();
        assert_eq!(earlier_attempt(&group.bytes, &chain_id(), &after), None);
        assert_eq!(records_of(b"[]"), None);
        assert_eq!(records_of(b"[1]"), None);
        assert_eq!(records_of(b"not json"), None);
    }
}
