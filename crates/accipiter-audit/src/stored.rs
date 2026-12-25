//! The chains the durable place holds, read whole, group by group (AUD-6.5). Nothing is checked here: an object
//! that does not read as records is kept as such, for verification to report.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_ports::{ObjectKey, ObjectStore, StoreError};

use crate::chain;
use crate::group;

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
