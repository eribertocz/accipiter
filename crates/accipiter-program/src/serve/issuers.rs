//! The record of the changes of the trusted issuers at start-up (AUD-3.6).
//!
//! The issuers last recorded are kept in the durable place at `identity/issuers.json`: their
//! compared fields, the hash of those fields, and the `chain_id` and `seq` of the record that
//! recorded them. At start-up a replica compares its issuers with them by that hash. On a
//! difference it first replaces the file "only if unchanged" (OPS-2.3) with its issuers, without
//! a record yet: that claim is what lets replicas that start together with the same issuers
//! write one record between them, since the replica whose claim is rejected reads the file
//! again and finds its issuers there. The claimer then writes the one `system` record
//! `issuers_changed` and completes the file with the record's `chain_id` and `seq`. A record
//! that cannot be written stops the start (AUD-1.2); the file is then put back as it was, so
//! the next start records the change. With no file, every issuer is `added`.

use accipiter_identity::ComparedIssuers;
use accipiter_ports::{
    AuditEvent, AuditTrail, ConditionalWrite, ObjectKey, ObjectStore, StoreError, Version,
};
use serde_json::{Map, Value};

/// Where the issuers last recorded are kept in the durable place (AUD-3.6).
const ISSUERS_FILE: &str = "identity/issuers.json";

/// The change of the issuers could not be compared, claimed or recorded: the start stops
/// (AUD-1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IssuersNotRecorded;

impl From<StoreError> for IssuersNotRecorded {
    fn from(_: StoreError) -> Self {
        Self
    }
}

/// What the file holds, as read.
struct Recorded {
    /// The hash of the compared fields.
    hash: String,
    /// The compared fields.
    issuers: ComparedIssuers,
}

/// Compares `declared` with the issuers last recorded in `store` and, on a difference, writes
/// one `system` record `issuers_changed` to `trail` (AUD-3.6). Nothing is written when another
/// replica already holds `declared` in the file, recorded or about to be.
///
/// # Errors
///
/// [`IssuersNotRecorded`] when the file cannot be read or written, does not hold what this
/// module writes, or the record is not confirmed (AUD-1.2).
pub async fn record_issuer_changes<S: ObjectStore>(
    store: &S,
    trail: &dyn AuditTrail,
    declared: &ComparedIssuers,
) -> Result<(), IssuersNotRecorded> {
    let key = ObjectKey::new(ISSUERS_FILE).ok_or(IssuersNotRecorded)?;
    let hash = declared.hash();
    loop {
        let found = store.read(&key).await?;
        let previous = found
            .as_ref()
            .map(|object| read(&object.bytes))
            .transpose()?;
        if previous
            .as_ref()
            .is_some_and(|recorded| recorded.hash == hash)
        {
            return Ok(());
        }
        let claim = contents(&hash, declared, None)?;
        let written = match &found {
            None => store.create(&key, claim).await?,
            Some(object) => store.update(&key, claim, &object.version).await?,
        };
        let ConditionalWrite::Written(claimed) = written else {
            continue;
        };
        let before = previous.map_or_else(ComparedIssuers::default, |recorded| recorded.issuers);
        let event = AuditEvent::IssuersChanged {
            changes: declared.changes(&before),
        };
        let Ok(position) = trail.record(&event).await else {
            let restored = match found {
                Some(object) => Ok(object.bytes),
                None => contents(&before.hash(), &before, None),
            };
            if let Ok(restored) = restored {
                let _ = store.update(&key, restored, &claimed).await;
            }
            return Err(IssuersNotRecorded);
        };
        let position = Some((position.chain_id.as_str(), position.seq.get()));
        if let Ok(done) = contents(&hash, declared, position) {
            complete(store, &key, done, &claimed).await;
        }
        return Ok(());
    }
}

/// Completes the claim at `claimed` with `done`. The record is already written: a file left as
/// the claim holds the same issuers, so a later start records nothing again.
async fn complete<S: ObjectStore>(store: &S, key: &ObjectKey, done: Vec<u8>, claimed: &Version) {
    let _ = store.update(key, done, claimed).await;
}

/// The content of the file: the hash, the compared fields of `issuers`, and the position of
/// their record when it is written.
///
/// # Errors
///
/// [`IssuersNotRecorded`] when it cannot be written as JSON.
fn contents(
    hash: &str,
    issuers: &ComparedIssuers,
    position: Option<(&str, u64)>,
) -> Result<Vec<u8>, IssuersNotRecorded> {
    let mut document = Map::new();
    document.insert("hash".to_owned(), Value::from(hash));
    let issuers = serde_json::to_value(issuers).map_err(|_| IssuersNotRecorded)?;
    document.insert("issuers".to_owned(), issuers);
    if let Some((chain_id, seq)) = position {
        document.insert("chain_id".to_owned(), Value::from(chain_id));
        document.insert("seq".to_owned(), Value::from(seq));
    }
    serde_json::to_vec(&document).map_err(|_| IssuersNotRecorded)
}

/// The hash and the issuers of the file `bytes`.
///
/// # Errors
///
/// [`IssuersNotRecorded`] when it does not hold them.
fn read(bytes: &[u8]) -> Result<Recorded, IssuersNotRecorded> {
    let mut document: Value = serde_json::from_slice(bytes).map_err(|_| IssuersNotRecorded)?;
    let hash = document
        .get("hash")
        .and_then(Value::as_str)
        .ok_or(IssuersNotRecorded)?
        .to_owned();
    let issuers = document
        .get_mut("issuers")
        .map(Value::take)
        .ok_or(IssuersNotRecorded)?;
    let issuers = serde_json::from_value(issuers).map_err(|_| IssuersNotRecorded)?;
    Ok(Recorded { hash, issuers })
}

#[cfg(test)]
mod tests;
