//! What the expiry verifies of each chain before it deletes the records of a day (AUD-9.9a): its
//! summaries (AUD-9.3a), then the records after the latest one with the checks of verification
//! ([`Kept`], AUD-8.3a), and that the first record kept continues the last one to delete.

use accipiter_ports::{ObjectStore, StoreError, UtcDay};

use super::work::group_day;
use crate::fields;
use crate::seal::SealKeySet;
use crate::stored::{StoredChain, StoredGroup};
use crate::summary::{self, Summaries, Summary};
use crate::verify::{Kept, continues};

/// One chain whose records verify, ready for the work of a day.
pub(super) struct ChainWork<'a> {
    /// The chain.
    pub(super) chain: &'a StoredChain,
    /// Its latest summary.
    pub(super) latest: Option<&'a Summary>,
    /// The records that were verified: every group after the latest summary up to the last one
    /// with a record on or before the day, whose receipts are deleted (RCP-5.1a).
    pub(super) checked: Kept<'a>,
    /// Every group after the latest summary: those of `checked`, then the rest of the chain.
    uncovered: &'a [StoredGroup],
    /// The groups to delete, the first of those of `checked`.
    expired: &'a [StoredGroup],
}

impl ChainWork<'_> {
    /// Whether the chain agrees with a seal that names its record `seq` with the hash `hash`. When
    /// the record is after those of `checked`, every record up to it must verify too (AUD-9.9a): a
    /// chain that no longer holds it does not agree.
    pub(super) fn agrees(&self, seq: u64, hash: &str) -> bool {
        if self.checked.last_seq().is_some_and(|last| seq <= last) {
            return self.checked.holds(seq, hash);
        }
        let before = |group: &&StoredGroup| group.first_seq.is_none_or(|first| first <= seq);
        let (sealed, _) = self
            .uncovered
            .split_at(self.uncovered.iter().take_while(before).count());
        let sealed = Kept::new(&self.chain.chain_id, sealed, self.latest);
        sealed.discrepancy().is_none() && sealed.holds(seq, hash)
    }

    /// The summary to write for `day`, of the groups to delete (AUD-9.3); `None` when there are
    /// none, or when the chain already has a summary of that day or of a later one: the groups it
    /// does not cover then go with a later day.
    pub(super) fn summary(&self, day: UtcDay) -> Option<Summary> {
        if self.latest.is_some_and(|latest| latest.period >= day) {
            return None;
        }
        let first = self.expired.first()?.records.as_ref()?.first()?;
        let last = self.expired.last()?.records.as_ref()?.last()?;
        Some(Summary {
            period: day,
            first_seq: fields::seq(first)?,
            last_seq: fields::seq(last)?,
            last_hash: fields::hash(last)?.to_owned(),
        })
    }
}

/// Whether `summary` covers the whole of `group`: an interrupted work left it.
pub(super) fn covers(summary: &Summary, group: &StoredGroup) -> bool {
    let covered = |seq: Option<u64>| seq.is_some_and(|seq| seq <= summary.last_seq);
    covered(group.first_seq)
        && group
            .records
            .iter()
            .flatten()
            .all(|record| covered(fields::seq(record)))
}

/// Whether `group` has a record on or before `day`: the group goes with it, or with a later day but
/// the receipts of those records go with `day` (RCP-5.1a).
fn has_record_by(group: &StoredGroup, day: UtcDay) -> bool {
    group
        .records
        .iter()
        .flatten()
        .any(|record| fields::day(record).is_some_and(|of| of <= day))
}

/// Whether the work of `day` looks at the records of `chain`: a group has a record on or before
/// it, or the day of the first group cannot be read.
fn is_concerned(chain: &StoredChain, day: UtcDay) -> bool {
    let undated = |group: &StoredGroup| group_day(group).is_none();
    chain.groups.first().is_some_and(undated)
        || chain.groups.iter().any(|group| has_record_by(group, day))
}

/// The summaries of `store` that the work of `day` depends on, checked with `keys`: every one of
/// a chain of `chains` with records to delete, and that of `day` of any chain.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(super) async fn summaries<S: ObjectStore>(
    store: &S,
    chains: &[StoredChain],
    keys: &SealKeySet,
    day: UtcDay,
) -> Result<Summaries, StoreError> {
    let listed = summary::listed(store).await?;
    let needed = listed.iter().filter(|key| {
        let name = summary::chain_of(key);
        summary::key(name, day).as_ref() == Some(*key)
            || chains
                .iter()
                .any(|chain| chain.chain_id == name && is_concerned(chain, day))
    });
    summary::read_all(store, needed, keys).await
}

/// The work of `day` on each chain of `chains` whose `summaries` are valid and whose records
/// verify; a chain that does not pass has none.
pub(super) fn passed<'a>(
    chains: &'a [StoredChain],
    summaries: &'a Summaries,
    day: UtcDay,
) -> Vec<ChainWork<'a>> {
    chains
        .iter()
        .filter(|chain| !summaries.invalid.contains(&chain.chain_id))
        .filter_map(|chain| work_of(chain, summaries.latest.get(&chain.chain_id), day))
        .collect()
}

/// The work of `day` on `chain`, whose latest summary is `latest`; `None` when its records do not
/// verify.
///
/// Those groups and the one after them must be readable up to the day of their last record. When
/// one is not, nobody can tell whether it goes with `day`, and its period key might be the one
/// deleted.
fn work_of<'a>(
    chain: &'a StoredChain,
    latest: Option<&'a Summary>,
    day: UtcDay,
) -> Option<ChainWork<'a>> {
    let goes = |group: &StoredGroup| group_day(group).is_some_and(|last| last <= day);
    let left = |group: &&StoredGroup| latest.is_some_and(|latest| covers(latest, group));
    let (_, uncovered) = chain
        .groups
        .split_at(chain.groups.iter().take_while(left).count());
    let looked_at = uncovered
        .iter()
        .rposition(|group| has_record_by(group, day));
    let (groups, after) = uncovered.split_at(looked_at.map_or(0, |last| last + 1));
    let checked = Kept::new(&chain.chain_id, groups, latest);
    let dated = groups.iter().all(|group| group_day(group).is_some());
    if !dated || checked.discrepancy().is_some() || !is_continued(groups, after) {
        return None;
    }
    let (expired, _) = groups.split_at(groups.iter().take_while(|group| goes(group)).count());
    Some(ChainWork {
        chain,
        latest,
        checked,
        uncovered,
        expired,
    })
}

/// Whether the first group of `after`, if any, has a day and its first record carries the
/// sequence number and the hash that follow the last record of `groups`, if any.
fn is_continued(groups: &[StoredGroup], after: &[StoredGroup]) -> bool {
    let Some(next) = after.first() else {
        return true;
    };
    let last = groups
        .last()
        .and_then(|group| group.records.as_ref()?.last());
    let first = next.records.as_ref().and_then(|records| records.first());
    group_day(next).is_some()
        && last.is_none_or(|last| {
            first
                .zip(fields::seq(last))
                .is_some_and(|(first, seq)| continues(first, seq, fields::hash(last)))
        })
}
