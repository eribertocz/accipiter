//! What the durable place holds of the audit log, read whole: every chain, group by group, and
//! the summaries of the deleted periods (AUD-6.5, AUD-9.3). Nothing is checked here: an object
//! that does not read as records is kept as such, for verification to report.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_ports::{ObjectKey, ObjectStore, StoreError};

use crate::chain;
use crate::group;

/// The first segment of the keys of the summaries (AUD-9.9).
pub(crate) const SUMMARIES: &str = "audit-summaries";

/// One object of a chain.
#[derive(Debug, Clone)]
pub(crate) struct StoredGroup {
    /// Its key.
    pub(crate) key: ObjectKey,
    /// The sequence number its key names.
    pub(crate) first_seq: Option<u64>,
    /// Its records, `None` when it does not read as a group or a single record (AUD-6.5).
    pub(crate) records: Option<Vec<Map<String, Value>>>,
}

/// One chain of the durable place, its objects in the order of their keys.
#[derive(Debug, Clone)]
pub(crate) struct StoredChain {
    /// The `chain_id` its keys name.
    pub(crate) chain_id: String,
    /// Its objects.
    pub(crate) groups: Vec<StoredGroup>,
}

impl StoredChain {
    /// Every record that reads, in the order of the objects.
    pub(crate) fn records(&self) -> impl Iterator<Item = &Map<String, Value>> {
        self.groups
            .iter()
            .filter_map(|group| group.records.as_ref())
            .flatten()
    }
}

/// The summary of a deleted period of one chain (AUD-9.3, AUD-9.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    /// The UTC day, `YYYY-MM-DD`.
    pub(crate) period: String,
    /// The last sequence number deleted.
    pub(crate) last_seq: u64,
    /// The hash of the last record deleted.
    pub(crate) last_hash: String,
}

/// Every chain of `store`, in ascending order of `chain_id`.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read, or a listed object is
/// gone.
pub(crate) async fn chains<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<Vec<StoredChain>, StoreError> {
    let prefix = chain::chains_prefix().map_err(|_| StoreError::Unavailable)?;
    let mut by_chain: BTreeMap<String, Vec<StoredGroup>> = BTreeMap::new();
    for entry in store.list(Some(&prefix)).await? {
        let Some(chain_id) = chain::chain_of(&entry.key).map(str::to_owned) else {
            continue;
        };
        let stored = store
            .read(&entry.key)
            .await?
            .ok_or(StoreError::Unavailable)?;
        by_chain.entry(chain_id).or_default().push(StoredGroup {
            first_seq: chain::seq_of(&entry.key),
            records: group::records_of(&stored.bytes),
            key: entry.key,
        });
    }
    Ok(by_chain
        .into_iter()
        .map(|(chain_id, groups)| StoredChain { chain_id, groups })
        .collect())
}

/// The key of the summary of `chain_id` for `period` (AUD-9.9).
pub(crate) fn summary_key(chain_id: &str, period: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{SUMMARIES}/{chain_id}/{period}.json"))
}

/// The latest summary of each chain, by `chain_id`: the one of its latest period (AUD-9.10). A
/// summary that does not read as one is left out.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(crate) async fn latest_summaries<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<BTreeMap<String, Summary>, StoreError> {
    let prefix = ObjectKey::new(SUMMARIES).ok_or(StoreError::Unavailable)?;
    let mut latest = BTreeMap::new();
    for entry in store.list(Some(&prefix)).await? {
        let Some(stored) = store.read(&entry.key).await? else {
            continue;
        };
        if let Some((chain_id, summary)) = read_summary(&stored.bytes) {
            let newer = latest
                .get(&chain_id)
                .is_none_or(|known: &Summary| known.period < summary.period);
            if newer {
                latest.insert(chain_id, summary);
            }
        }
    }
    Ok(latest)
}

/// The chain and the summary of `bytes`.
pub(crate) fn read_summary(bytes: &[u8]) -> Option<(String, Summary)> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let summary = Summary {
        period: value.get("period")?.as_str()?.to_owned(),
        last_seq: value.get("last_seq")?.as_u64()?,
        last_hash: value.get("last_hash")?.as_str()?.to_owned(),
    };
    Some((value.get("chain_id")?.as_str()?.to_owned(), summary))
}
