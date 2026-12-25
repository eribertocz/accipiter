//! The work of one expired day `D`, steps 1 to 4 of AUD-9.9: the groups of each chain whose last
//! record is on or before `D`, verified first (AUD-9.9a), one signed summary per chain "only if
//! absent", the groups deleted in ascending order, then the period key. Before any group of a
//! chain is deleted, the kept receipt of each `request` start record of `D` or before is deleted
//! (RCP-5.1a). Every step can run again without harm: deleting a receipt that is not there
//! succeeds.

use std::collections::BTreeSet;

use accipiter_ports::{DurableExpiryStore, ObjectKey, ObjectStore, StoreError, UtcDay};

use super::ExpirySeals;
use super::check::{self, ChainWork};
use super::seals::{self, Listed};
use crate::fields;
use crate::seal::SealKeySet;
use crate::stored::{self, StoredChain, StoredGroup};
use crate::summary;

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

/// How the work of a day ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DayWork {
    /// Every chain passed: its expired groups and the period key are gone.
    Ended,
    /// A chain does not verify: it is left whole, and the day keeps its period key (AUD-9.9a).
    Broken,
}

/// Steps 1 to 4 of AUD-9.9 for `day`, over the chains of `store`: they are verified with `seals`
/// before anything is written or deleted (AUD-9.9a).
///
/// The seals are listed first, then their public keys and the chains are read, so that a record
/// sealed meanwhile is not taken for a missing one, nor its key for an unknown one. The chains are
/// read before the summaries: a group that another replica deleted meanwhile is then always covered
/// by a summary read here.
///
/// # Errors
///
/// [`StoreError::Unavailable`] at the first step that fails: the work stops there.
pub(super) async fn remove_day<E: DurableExpiryStore, S: ObjectStore>(
    store: &E,
    seals: &ExpirySeals<S>,
    day: UtcDay,
) -> Result<DayWork, StoreError> {
    let listed = Listed::of(&seals.place).await?;
    let keys = seals.trusted().await?;
    let chains = stored::chains(store).await?;
    let summaries = check::summaries(store, &chains, &keys, day).await?;
    let passed = check::passed(&chains, &summaries, day);
    let broken = seals::broken(&listed, &keys, &passed).await?;
    let mut ended = passed.len() == chains.len() && summaries.discrepancy.is_none();
    for work in &passed {
        ended &= !broken.contains(work.chain.chain_id.as_str())
            && remove_groups(store, seals, &keys, work, day).await?;
    }
    if !ended {
        return Ok(DayWork::Broken);
    }
    let period_key = ObjectKey::new(&format!("{PERIOD_KEYS}/{}.json", day.text()))
        .ok_or(StoreError::Unavailable)?;
    store.delete(&period_key).await?;
    Ok(DayWork::Ended)
}

/// Steps 2 and 3 of AUD-9.9 for one chain that passed: its summary for `day`, the receipts, then
/// the groups that a valid summary covers, in ascending order. `false`, with nothing deleted,
/// when another object that is not a valid summary was written there meanwhile.
async fn remove_groups<E: DurableExpiryStore, S: ObjectStore>(
    store: &E,
    seals: &ExpirySeals<S>,
    keys: &SealKeySet,
    work: &ChainWork<'_>,
    day: UtcDay,
) -> Result<bool, StoreError> {
    let chain_id = work.chain.chain_id.as_str();
    let written = match work.summary(day) {
        Some(summary) => match summary::write(store, chain_id, summary, &seals.key, keys).await? {
            Some(summary) => Some(summary),
            None => return Ok(false),
        },
        None => None,
    };
    delete_receipts(store, work.chain, day).await?;
    let covered = |group: &&StoredGroup| {
        [work.latest, written.as_ref()]
            .into_iter()
            .flatten()
            .any(|summary| check::covers(summary, group))
    };
    for group in work.chain.groups.iter().take_while(covered) {
        store.delete(&group.key).await?;
    }
    Ok(true)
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
