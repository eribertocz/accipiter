//! The confirmed records of a chain after a sequence number, each with the JSON that Search
//! returns for it (AUD-1.5, AUD-8.1a, AUD-8.7).
//!
//! Only this component reads the audit log (AUD-1.5): forwarding to the security system reads it
//! through [`records_after`] and [`chains`], and Search turns each record into its answer with
//! [`search_json`].

use std::collections::BTreeSet;
use std::num::{NonZeroU64, NonZeroUsize};

use serde_json::{Map, Value};

use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ObjectEntry, ObjectStore, UtcTimestamp};

use crate::chain::{self, Position};
use crate::group;
use crate::reading::ChainReadFailure;
use crate::time::parse_record_time;

/// The member of a record that holds its sealed part, which never leaves in clear (AUD-8.1).
const SEALED: &str = "sealed";

/// A record confirmed in the audit log, as forwarding hands it to the security system
/// (AUD-8.7). It holds the clear-text part only: never the sealed part.
#[derive(Clone, PartialEq, Eq)]
pub struct ConfirmedRecord {
    /// The `chain_id` of its chain.
    pub chain_id: String,
    /// Its sequence number in that chain.
    pub seq: NonZeroU64,
    /// Its instant (`time`).
    pub time: UtcTimestamp,
    /// Its category (`kind`).
    pub category: String,
    /// Its hash, `sha256:` and 64 lower-case hexadecimal digits.
    pub hash: String,
    /// The JSON that Search returns for it: the record without `sealed` (AUD-8.1a).
    pub search_json: String,
}

impl std::fmt::Debug for ConfirmedRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConfirmedRecord")
            .field("chain_id", &self.chain_id)
            .field("seq", &self.seq)
            .finish_non_exhaustive()
    }
}

/// The JSON that Search returns for `record`: its form of `contracts/audit-record.md` without
/// `sealed` (AUD-8.1a), in its RFC 8785 canonical form, so that the same record always gives the
/// same text (ENG-4.1). `None` when it cannot be written as canonical JSON.
#[must_use]
pub fn search_json(record: &Map<String, Value>) -> Option<String> {
    let mut clear = record.clone();
    clear.remove(SEALED);
    canonical_json(&Value::Object(clear)).ok()
}

/// Every chain that has a group in `store`, in ascending order.
///
/// # Errors
///
/// [`ChainReadFailure::Unavailable`] when the store fails.
pub async fn chains<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<Vec<RequestId>, ChainReadFailure> {
    let prefix = chain::every_chain_prefix().map_err(|_| ChainReadFailure::Unavailable)?;
    let listed = store
        .list(Some(&prefix))
        .await
        .map_err(|_| ChainReadFailure::Unavailable)?;
    let found: BTreeSet<String> = listed
        .iter()
        .filter_map(|entry| chain::chain_of_key(&entry.key))
        .map(|chain_id| chain_id.to_string())
        .collect();
    Ok(found
        .iter()
        .filter_map(|chain_id| RequestId::parse(chain_id).ok())
        .collect())
}

/// At most `limit` confirmed records of the chain `chain_id` in `store` whose sequence number is
/// above `after`, in order of sequence numbers (AUD-8.8). Only the groups from the one that holds
/// the record after `after` are read; each record must continue the one before it (AUD-6.2). The
/// answer ends before an object that does not, unless nothing comes before it.
///
/// # Errors
///
/// [`ChainReadFailure::Unavailable`] when the store fails; [`ChainReadFailure::Broken`] when the
/// next object does not continue the chain, or a record of it has no instant or category.
pub async fn records_after<S: ObjectStore + ?Sized>(
    store: &S,
    chain_id: &RequestId,
    after: u64,
    limit: NonZeroUsize,
) -> Result<Vec<ConfirmedRecord>, ChainReadFailure> {
    let prefix = chain::chain_prefix(chain_id).map_err(|_| ChainReadFailure::Unavailable)?;
    let listed = store
        .list(Some(&prefix))
        .await
        .map_err(|_| ChainReadFailure::Unavailable)?;
    let groups = numbered(listed, chain_id)?;
    let next = after.saturating_add(1);
    let start = groups
        .partition_point(|(first, _)| first.get() <= next)
        .saturating_sub(1);
    let mut found = Vec::new();
    match read_on(store, chain_id, &groups, start, (after, limit), &mut found).await {
        Err(ChainReadFailure::Broken { .. }) if !found.is_empty() => Ok(found),
        Err(failure) => Err(failure),
        Ok(()) => Ok(found),
    }
}

/// Adds to `found` the records of `groups`, from the one at `start`, that follow the sequence
/// number of `span`, until there are as many as its limit.
async fn read_on<S: ObjectStore + ?Sized>(
    store: &S,
    chain_id: &RequestId,
    groups: &[(NonZeroU64, ObjectEntry)],
    start: usize,
    (after, limit): (u64, NonZeroUsize),
    found: &mut Vec<ConfirmedRecord>,
) -> Result<(), ChainReadFailure> {
    let mut position: Option<Position> = None;
    for (first, entry) in groups.iter().skip(start) {
        let broken = || broken_at(entry);
        let stored = store
            .read(&entry.key)
            .await
            .map_err(|_| ChainReadFailure::Unavailable)?
            .ok_or(ChainReadFailure::Unavailable)?;
        let records = group::records_of(&stored.bytes).ok_or_else(broken)?;
        let mut current = match position.take() {
            Some(current) => current,
            None => starting_at(*first, records.first()).ok_or_else(broken)?,
        };
        for record in records {
            let following = chain::follow(&record, chain_id, &current).ok_or_else(broken)?;
            if current.seq.get() > after {
                found.push(confirmed(&record, chain_id, current.seq).ok_or_else(broken)?);
                if found.len() >= limit.get() {
                    return Ok(());
                }
            }
            current = following;
        }
        position = Some(current);
    }
    Ok(())
}

/// The groups of `chain_id` among `listed`, each with its first sequence number, in order.
fn numbered(
    listed: Vec<ObjectEntry>,
    chain_id: &RequestId,
) -> Result<Vec<(NonZeroU64, ObjectEntry)>, ChainReadFailure> {
    listed
        .into_iter()
        .map(|entry| match chain::seq_of_key(&entry.key, chain_id) {
            Some(first) => Ok((first, entry)),
            None => Err(broken_at(&entry)),
        })
        .collect()
}

fn broken_at(entry: &ObjectEntry) -> ChainReadFailure {
    ChainReadFailure::Broken {
        key: entry.key.as_str().to_owned(),
    }
}

/// The position of the first record of a group read without the groups before it: its own
/// `seq` and `prev_hash`, which the next records must continue.
fn starting_at(first: NonZeroU64, record: Option<&Map<String, Value>>) -> Option<Position> {
    let prev_hash = match record?.get("prev_hash")? {
        Value::Null => None,
        Value::String(hash) => Some(hash.clone()),
        _ => return None,
    };
    Some(Position {
        seq: first,
        prev_hash,
    })
}

/// `record`, at `seq` of `chain_id`, as forwarding hands it on.
fn confirmed(
    record: &Map<String, Value>,
    chain_id: &RequestId,
    seq: NonZeroU64,
) -> Option<ConfirmedRecord> {
    let text = |name: &str| record.get(name)?.as_str().map(str::to_owned);
    Some(ConfirmedRecord {
        chain_id: chain_id.to_string(),
        seq,
        time: parse_record_time(&text("time")?)?,
        category: text("kind")?,
        hash: text("hash")?,
        search_json: search_json(record)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aud_8_1a_the_search_json_is_the_canonical_record_without_its_sealed_part() {
        let record = json!({"seq": 1, "kind": "request", "sealed": {"ciphertext": "x"}});
        let Value::Object(record) = record else {
            panic!("an object")
        };
        assert_eq!(
            search_json(&record).as_deref(),
            Some(r#"{"kind":"request","seq":1}"#)
        );
    }
}
