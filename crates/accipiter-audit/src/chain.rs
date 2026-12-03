//! The chain of records (AUD-6.2, AUD-3.5): the chain fields, the hash and the object key.

use std::fmt::Write as _;
use std::num::NonZeroU64;

use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value, json};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ObjectKey, UtcTimestamp};

use crate::error::AuditError;
use crate::time::record_time;

/// The `contract` of every record.
const CONTRACT: &str = "accipiter.audit_record";
/// The `contract_version` this component writes.
const CONTRACT_VERSION: &str = "1.0.0";
/// The first segment of every record key (AUD-3.5).
const PREFIX: &str = "audit";

/// Where the next record of a chain goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Position {
    /// Its `seq`.
    pub(crate) seq: NonZeroU64,
    /// Its `prev_hash`: the hash of the previous record, `None` for the first one.
    pub(crate) prev_hash: Option<String>,
}

impl Position {
    /// The position of the first record of a chain.
    pub(crate) const fn first() -> Self {
        Self {
            seq: NonZeroU64::MIN,
            prev_hash: None,
        }
    }

    /// The position after the record whose hash is `hash`.
    pub(crate) fn after(&self, hash: String) -> Self {
        Self {
            seq: self.seq.saturating_add(1),
            prev_hash: Some(hash),
        }
    }
}

/// A record ready to be written: its key, its canonical bytes and its hash.
#[derive(Debug)]
pub(crate) struct Sealed {
    pub(crate) key: ObjectKey,
    pub(crate) bytes: Vec<u8>,
    pub(crate) hash: String,
}

/// The key of the record `seq` of the chain `chain_id`: `audit/<chain_id>/<seq>.json`, with
/// `seq` in 20 decimal digits with leading zeros (AUD-3.5).
pub(crate) fn record_key(chain_id: &RequestId, seq: NonZeroU64) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}/{seq:020}.json")).ok_or(AuditError::Internal)
}

/// The prefix of the keys of the chain `chain_id`.
pub(crate) fn chain_prefix(chain_id: &RequestId) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}")).ok_or(AuditError::Internal)
}

/// `sha256:` and the 64 lower-case hexadecimal digits of the SHA-256 of the canonical form of
/// `document` without its `hash` (AUD-6.2, AUD-3.5).
pub(crate) fn hash_of(document: &Map<String, Value>) -> Result<String, AuditError> {
    let mut without_hash = document.clone();
    without_hash.remove("hash");
    let canonical =
        canonical_json(&Value::Object(without_hash)).map_err(|_| AuditError::Internal)?;
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, canonical.as_bytes()).as_ref() {
        write!(text, "{byte:02x}").map_err(|_| AuditError::Internal)?;
    }
    Ok(text)
}

/// Completes `body` into the record at `position` of `chain_id`, at the instant `now`, and
/// writes it in its canonical form (AUD-3.5).
pub(crate) fn seal(
    mut body: Map<String, Value>,
    chain_id: &RequestId,
    position: &Position,
    now: UtcTimestamp,
) -> Result<Sealed, AuditError> {
    body.insert("contract".to_owned(), json!(CONTRACT));
    body.insert("contract_version".to_owned(), json!(CONTRACT_VERSION));
    body.insert("chain_id".to_owned(), json!(chain_id.to_string()));
    body.insert("seq".to_owned(), json!(position.seq.get()));
    body.insert("prev_hash".to_owned(), json!(position.prev_hash));
    body.insert("time".to_owned(), json!(record_time(now)));
    let hash = hash_of(&body)?;
    body.insert("hash".to_owned(), json!(hash));
    let canonical = canonical_json(&Value::Object(body)).map_err(|_| AuditError::Internal)?;
    Ok(Sealed {
        key: record_key(chain_id, position.seq)?,
        bytes: canonical.into_bytes(),
        hash,
    })
}

/// The hash of `bytes` when they are a record of `chain_id` at `position` whose stored hash is
/// its own: a record an earlier attempt wrote at that position before its confirmation was
/// lost. `None` for anything else.
pub(crate) fn earlier_attempt(
    bytes: &[u8],
    chain_id: &RequestId,
    position: &Position,
) -> Option<String> {
    let Ok(Value::Object(document)) = serde_json::from_slice::<Value>(bytes) else {
        return None;
    };
    let stored = document.get("hash")?.as_str()?.to_owned();
    let belongs = document.get("chain_id") == Some(&json!(chain_id.to_string()))
        && document.get("seq") == Some(&json!(position.seq.get()))
        && document.get("prev_hash") == Some(&json!(position.prev_hash));
    (belongs && hash_of(&document).ok()? == stored).then_some(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_id() -> RequestId {
        RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap()
    }

    #[test]
    fn aud_3_5_the_key_has_the_chain_and_twenty_digits_of_seq() {
        let key = record_key(&chain_id(), NonZeroU64::new(48_213).unwrap()).unwrap();
        assert_eq!(
            key.as_str(),
            "audit/0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b/00000000000000048213.json"
        );
        assert!(key.is_under(&chain_prefix(&chain_id()).unwrap()));
    }

    #[test]
    fn aud_6_2_a_record_is_recognised_only_with_its_own_hash_at_its_position() {
        let position = Position::first();
        let sealed = seal(
            Map::new(),
            &chain_id(),
            &position,
            UtcTimestamp::from_unix_nanoseconds(0),
        )
        .unwrap();
        assert_eq!(sealed.hash.len(), 71);
        assert_eq!(
            earlier_attempt(&sealed.bytes, &chain_id(), &position),
            Some(sealed.hash.clone())
        );
        let next = position.after(sealed.hash.clone());
        assert_eq!(earlier_attempt(&sealed.bytes, &chain_id(), &next), None);
        let tampered = String::from_utf8(sealed.bytes)
            .unwrap()
            .replace("1970", "1971");
        assert_eq!(
            earlier_attempt(tampered.as_bytes(), &chain_id(), &position),
            None
        );
    }
}
