//! The object of a group (AUD-6.5): the canonical array of its records, keyed by its first
//! sequence number. An object of 0.3.0 or 0.4.0, a single record, is read as a group of one.

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditError, ObjectKey, UtcTimestamp};

use crate::chain::{self, Position};
use crate::sealing::PeriodSealer;

/// The fields of one record that come from its event, and the clear content of its sealed part,
/// encrypted once its position is known (AUD-5.2b).
#[derive(Debug, Clone, Default)]
pub(crate) struct Body {
    /// The fields of the record.
    pub(crate) fields: Map<String, Value>,
    /// The document to seal, `None` when the record has nothing to seal.
    pub(crate) sealed: Option<Value>,
}

impl Body {
    /// A record with nothing to seal.
    pub(crate) const fn clear(fields: Map<String, Value>) -> Self {
        Self {
            fields,
            sealed: None,
        }
    }
}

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
/// the instant `now`, and writes them as one canonical array (AUD-6.3, AUD-6.5). The sealed part
/// of each record is encrypted with `sealer`, the key of the period of `now`, and the associated
/// data `<chain_id>:<seq>`, before its hash is computed, so the hash covers the ciphertext
/// (AUD-5.2b, AUD-5.4).
///
/// # Errors
///
/// [`AuditError::Internal`] when a record cannot be written as canonical JSON, or has something
/// to seal without `sealer`.
pub(crate) fn seal(
    bodies: Vec<Body>,
    chain_id: &RequestId,
    start: &Position,
    now: UtcTimestamp,
    sealer: Option<&PeriodSealer<'_>>,
) -> Result<SealedGroup, AuditError> {
    let mut position = start.clone();
    let mut records = Vec::with_capacity(bodies.len());
    let mut hashes = Vec::with_capacity(bodies.len());
    for body in bodies {
        let mut fields = body.fields;
        if let Some(document) = &body.sealed {
            let sealer = sealer.ok_or(AuditError::Internal)?;
            let record = format!("{chain_id}:{}", position.seq);
            fields.insert("sealed".to_owned(), sealer.seal(document, &record)?);
        }
        let (record, hash) = chain::complete(fields, chain_id, &position, now)?;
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
        let bodies = (0..count).map(|_| Body::default()).collect();
        seal(
            bodies,
            &chain_id(),
            &Position::first(),
            UtcTimestamp::from_unix_nanoseconds(0),
            None,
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

    fn sealed_group(sealer: &PeriodSealer<'_>) -> Vec<Map<String, Value>> {
        let bodies = (1..=6)
            .map(|number| Body {
                fields: Map::new(),
                sealed: Some(serde_json::json!({"request": {"number": number}})),
            })
            .collect();
        let group = seal(
            bodies,
            &chain_id(),
            &Position::first(),
            UtcTimestamp::from_unix_nanoseconds(0),
            Some(sealer),
        )
        .unwrap();
        records_of(&group.bytes).unwrap()
    }

    fn sealer(randomness: &accipiter_ports::SeededRandomness) -> PeriodSealer<'_> {
        PeriodSealer {
            period: "1970-01-01".to_owned(),
            key: crate::sealing::PeriodKey::draw(randomness).unwrap(),
            randomness,
        }
    }

    #[test]
    fn aud_5_2b_a_sealed_part_copied_into_another_record_does_not_decrypt() {
        let randomness = accipiter_ports::SeededRandomness::new(9);
        let sealer = sealer(&randomness);
        let records = sealed_group(&sealer);
        let name = |seq: u64| format!("{}:{seq}", chain_id());
        let fifth = &records[4]["sealed"];
        assert_eq!(
            crate::sealing::open(&sealer.key, fifth, &name(5)),
            Some(serde_json::json!({"request": {"number": 5}}))
        );
        assert_eq!(crate::sealing::open(&sealer.key, fifth, &name(6)), None);
    }

    #[test]
    fn aud_5_4_the_hash_covers_the_ciphertext_and_is_verified_without_keys() {
        let randomness = accipiter_ports::SeededRandomness::new(9);
        let records = sealed_group(&sealer(&randomness));
        assert!(follow_all(&records, &chain_id(), &Position::first()).is_some());
        let mut altered = records;
        altered[2]["sealed"]["ciphertext"] = Value::String("AAAA".to_owned());
        assert_eq!(follow_all(&altered, &chain_id(), &Position::first()), None);
    }
}
