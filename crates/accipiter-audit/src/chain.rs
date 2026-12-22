//! The chain of records (AUD-6.2, AUD-3.5): the chain fields, the hash and the object key.

use std::fmt::Write as _;
use std::num::NonZeroU64;

use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value, json};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditError, ObjectKey, UtcTimestamp};

use crate::time::record_time;

/// The `contract` of every record.
const CONTRACT: &str = "accipiter.audit_record";
/// The `contract_version` this component writes.
const CONTRACT_VERSION: &str = "1.0.0";
/// The first segment of every record key (AUD-3.5).
pub(crate) const PREFIX: &str = "audit";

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

/// The key of the group of the chain `chain_id` whose first record is `seq`:
/// `audit/<chain_id>/<seq>.json`, with `seq` in 20 decimal digits with leading zeros (AUD-6.5).
pub(crate) fn record_key(chain_id: &RequestId, seq: NonZeroU64) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}/{seq:020}.json")).ok_or(AuditError::Internal)
}

/// The prefix of the keys of every chain.
pub(crate) fn chains_prefix() -> Result<ObjectKey, AuditError> {
    ObjectKey::new(PREFIX).ok_or(AuditError::Internal)
}

/// The `chain_id` of the group at `key`, when `key` is `audit/<chain_id>/<seq>.json`.
pub(crate) fn chain_of(key: &ObjectKey) -> Option<&str> {
    let mut segments = key.as_str().split('/');
    let (prefix, chain_id, object) = (segments.next()?, segments.next()?, segments.next()?);
    let is_group = prefix == PREFIX
        && segments.next().is_none()
        && !chain_id.is_empty()
        && object.strip_suffix(".json").is_some();
    is_group.then_some(chain_id)
}

/// The sequence number of the first record of the group at `key`, when it is
/// `audit/<chain_id>/<seq>.json` with `seq` in 20 decimal digits (AUD-6.5).
pub(crate) fn seq_of(key: &ObjectKey) -> Option<u64> {
    chain_of(key)?;
    let name = key.as_str().rsplit('/').next()?.strip_suffix(".json")?;
    let digits = name.len() == 20 && name.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| name.parse().ok()).flatten()
}

/// The prefix of the keys of the chain `chain_id`.
pub(crate) fn chain_prefix(chain_id: &RequestId) -> Result<ObjectKey, AuditError> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}")).ok_or(AuditError::Internal)
}

/// The prefix of the keys of every chain.
pub(crate) fn every_chain_prefix() -> Result<ObjectKey, AuditError> {
    ObjectKey::new(PREFIX).ok_or(AuditError::Internal)
}

/// The chain of a key `audit/<chain_id>/<seq>.json`, or `None` for any other key.
pub(crate) fn chain_of_key(key: &ObjectKey) -> Option<RequestId> {
    let mut segments = key.as_str().split('/');
    let (Some(PREFIX), Some(chain_id), Some(_), None) = (
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    ) else {
        return None;
    };
    RequestId::parse(chain_id).ok()
}

/// The first sequence number of the group at `key`, when `key` is the key of a group of
/// `chain_id`; `None` for any other key.
pub(crate) fn seq_of_key(key: &ObjectKey, chain_id: &RequestId) -> Option<NonZeroU64> {
    let digits = key
        .as_str()
        .strip_prefix(&format!("{PREFIX}/{chain_id}/"))?
        .strip_suffix(".json")?;
    if digits.len() != 20 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// `sha256:` and the 64 lower-case hexadecimal digits of the SHA-256 of the canonical form of
/// `document` without its `hash` (AUD-6.2, AUD-3.5).
pub(crate) fn hash_of(document: &Map<String, Value>) -> Result<String, AuditError> {
    let mut without_hash = document.clone();
    without_hash.remove("hash");
    let canonical =
        canonical_json(&Value::Object(without_hash)).map_err(|_| AuditError::Internal)?;
    Ok(sha256_reference(canonical.as_bytes()))
}

/// `sha256:` and the 64 lower-case hexadecimal digits of the SHA-256 of `bytes`: the form of
/// every hash of the audit log and of its seals (AUD-3.5, AUD-7.1a).
pub(crate) fn sha256_reference(bytes: &[u8]) -> String {
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, bytes).as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Completes `body` into the record at `position` of `chain_id`, at the instant `now`, and
/// answers it with its hash (AUD-3.5, AUD-6.2).
pub(crate) fn complete(
    mut body: Map<String, Value>,
    chain_id: &RequestId,
    position: &Position,
    now: UtcTimestamp,
) -> Result<(Map<String, Value>, String), AuditError> {
    body.insert("contract".to_owned(), json!(CONTRACT));
    body.insert("contract_version".to_owned(), json!(CONTRACT_VERSION));
    body.insert("chain_id".to_owned(), json!(chain_id.to_string()));
    body.insert("seq".to_owned(), json!(position.seq.get()));
    body.insert("prev_hash".to_owned(), json!(position.prev_hash));
    body.insert("time".to_owned(), json!(record_time(now)));
    let hash = hash_of(&body)?;
    body.insert("hash".to_owned(), json!(hash));
    Ok((body, hash))
}

/// The position after `record`, when it is a record of `chain_id` at `position` whose stored
/// hash is its own. `None` for anything else.
pub(crate) fn follow(
    record: &Map<String, Value>,
    chain_id: &RequestId,
    position: &Position,
) -> Option<Position> {
    let stored = record.get("hash")?.as_str()?.to_owned();
    let belongs = record.get("chain_id") == Some(&json!(chain_id.to_string()))
        && record.get("seq") == Some(&json!(position.seq.get()))
        && record.get("prev_hash") == Some(&json!(position.prev_hash));
    (belongs && hash_of(record).ok()? == stored).then(|| position.after(stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_id() -> RequestId {
        RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap()
    }

    #[test]
    fn aud_3_5c_the_key_has_the_chain_and_twenty_digits_of_seq() {
        let key = record_key(&chain_id(), NonZeroU64::new(48_213).unwrap()).unwrap();
        assert_eq!(
            key.as_str(),
            "audit/0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b/00000000000000048213.json"
        );
        assert!(key.is_under(&chain_prefix(&chain_id()).unwrap()));
        assert_eq!(seq_of_key(&key, &chain_id()), NonZeroU64::new(48_213));
        assert_eq!(chain_of_key(&key), Some(chain_id()));
        let other = ObjectKey::new("audit-forward/x.json").unwrap();
        assert_eq!(seq_of_key(&other, &chain_id()), None);
        assert_eq!(chain_of_key(&other), None);
    }

    #[test]
    fn aud_6_2_a_record_is_followed_only_with_its_own_hash_at_its_position() {
        let position = Position::first();
        let (record, hash) = complete(
            Map::new(),
            &chain_id(),
            &position,
            UtcTimestamp::from_unix_nanoseconds(0),
        )
        .unwrap();
        assert_eq!(hash.len(), 71);
        let next = position.after(hash.clone());
        assert_eq!(follow(&record, &chain_id(), &position), Some(next.clone()));
        assert_eq!(follow(&record, &chain_id(), &next), None);
        let mut tampered = record;
        tampered.insert("time".to_owned(), json!("1971-01-01T00:00:00.000000Z"));
        assert_eq!(follow(&tampered, &chain_id(), &position), None);
    }
}
