//! The work of one expired day `D`, steps 1 to 4 of AUD-9.9: the groups of each chain whose last
//! record is on or before `D`, one summary per chain "only if absent", the groups deleted in
//! ascending order, then the period key. Before any group of a chain is deleted, the kept
//! receipt of each `request` start record of `D` or before is deleted (RCP-5.1a). Every step can
//! run again without harm: deleting a receipt that is not there succeeds.

use std::collections::BTreeSet;

use serde_json::json;

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{DurableExpiryStore, ObjectKey, StoreError, UtcDay};

use crate::fields;
use crate::stored::{self, StoredChain, StoredGroup};

/// The first segment of the keys of the period keys (AUD-5.2a).
pub(super) const PERIOD_KEYS: &str = "audit-keys";

/// The first segment of the keys of the kept receipts, `receipts/<request_id>` (API-4.2,
/// RCP-5.1a).
const RECEIPTS: &str = "receipts";

/// The UTC day of the last record of `group`, `None` when it does not read.
pub(super) fn group_day(group: &StoredGroup) -> Option<UtcDay> {
    group.records.as_ref()?.last().and_then(fields::day)
}

/// The days that still have a period key in `store`.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed.
pub(super) async fn key_days<E: DurableExpiryStore>(
    store: &E,
) -> Result<BTreeSet<UtcDay>, StoreError> {
    let prefix = ObjectKey::new(PERIOD_KEYS).ok_or(StoreError::Unavailable)?;
    Ok(store
        .list(Some(&prefix))
        .await?
        .iter()
        .filter_map(|entry| {
            let name = entry
                .key
                .as_str()
                .strip_prefix(PERIOD_KEYS)?
                .strip_prefix('/')?;
            UtcDay::parse(name.strip_suffix(".json")?)
        })
        .collect())
}

/// Steps 1 to 4 of AUD-9.9 for `day` over `chains`, read from `store`.
///
/// # Errors
///
/// [`StoreError::Unavailable`] at the first step that fails: the work stops there.
pub(super) async fn remove_day<E: DurableExpiryStore>(
    store: &E,
    chains: &[StoredChain],
    day: UtcDay,
) -> Result<(), StoreError> {
    for chain in chains {
        delete_receipts(store, chain, day).await?;
        let expired: Vec<&StoredGroup> = chain
            .groups
            .iter()
            .take_while(|group| group_day(group).is_some_and(|last| last <= day))
            .collect();
        if expired.is_empty() {
            continue;
        }
        write_summary(store, &chain.chain_id, day, &expired).await?;
        for group in expired {
            store.delete(&group.key).await?;
        }
    }
    let period_key = ObjectKey::new(&format!("{PERIOD_KEYS}/{}.json", day.text()))
        .ok_or(StoreError::Unavailable)?;
    store.delete(&period_key).await
}

/// Deletes the kept receipt of each `request` start record of `chain` whose day is `day` or
/// before (RCP-5.1a). Those records are in the groups whose first record is on or before `day`:
/// the groups deleted now, and the one that goes with a later day because its last record is
/// after `day`.
async fn delete_receipts<E: DurableExpiryStore>(
    store: &E,
    chain: &StoredChain,
    day: UtcDay,
) -> Result<(), StoreError> {
    let records = chain
        .groups
        .iter()
        .take_while(|group| {
            group
                .records
                .as_ref()
                .and_then(|records| records.first())
                .and_then(fields::day)
                .is_some_and(|first| first <= day)
        })
        .filter_map(|group| group.records.as_ref())
        .flatten();
    for record in records {
        if !fields::is_request_start(record) || fields::day(record).is_none_or(|of| of > day) {
            continue;
        }
        let Some(request_id) = fields::request_id(record) else {
            continue;
        };
        let key =
            ObjectKey::new(&format!("{RECEIPTS}/{request_id}")).ok_or(StoreError::Unavailable)?;
        store.delete(&key).await?;
    }
    Ok(())
}

/// Step 2: the summary of the records of `groups` of `chain_id` for `day`, written "only if
/// absent" (AUD-9.3, AUD-9.9).
async fn write_summary<E: DurableExpiryStore>(
    store: &E,
    chain_id: &str,
    day: UtcDay,
    groups: &[&StoredGroup],
) -> Result<(), StoreError> {
    let mut records = groups
        .iter()
        .filter_map(|group| group.records.as_ref())
        .flatten();
    let first = records.next().ok_or(StoreError::Unavailable)?;
    let last = records.last().unwrap_or(first);
    let summary = json!({
        "chain_id": chain_id,
        "period": day.text(),
        "first_seq": fields::seq(first).ok_or(StoreError::Unavailable)?,
        "last_seq": fields::seq(last).ok_or(StoreError::Unavailable)?,
        "last_hash": fields::hash(last).ok_or(StoreError::Unavailable)?,
    });
    let canonical = canonical_json(&summary).map_err(|_| StoreError::Unavailable)?;
    let key = stored::summary_key(chain_id, &day.text()).ok_or(StoreError::Unavailable)?;
    store.create(&key, canonical.into_bytes()).await.map(|_| ())
}
