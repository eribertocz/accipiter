//! The seals that the expiry checks before it deletes the records of a day (AUD-9.9a): each seal
//! that names a position among them must be signed with a trusted key and match the record, and so
//! must the first one that names the last of them or a later record, up to which the chain must
//! verify.
//!
//! Only the seals of those days are read. The numbers and the instants of the seals grow together,
//! so the first one is found by halves; and a chain needs no seal after the first one that names
//! its last record to check, or a later one, since a seal names only chains with new records
//! (AUD-7.1).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::RequestId;
use accipiter_ports::{ObjectStore, StoreError, UtcTimestamp};

use super::check::ChainWork;
use crate::fields;
use crate::seal::{SealKeySet, number_of, seal_key, seals_prefix};
use crate::verify::StoredSeal;

/// How far apart the clocks of two replicas may be, in nanoseconds: one hour. The seals are read
/// from this long before the first record, because another replica may have written them.
const CLOCK_MARGIN: i128 = 3_600_000_000_000;
/// How many nanoseconds a millisecond has.
const NANOSECONDS_PER_MILLISECOND: i128 = 1_000_000;

/// A chain that waits for the seal of its last record to check, or of a later one.
struct Waiting<'a> {
    work: &'a ChainWork<'a>,
    /// The instant before which no record that `work` verified was written.
    since: Option<UtcTimestamp>,
    last_seq: u64,
}

/// The chains of `passed` that a seal of `listed` contradicts, checked with `keys`. The seals were
/// listed before the chains were read, so every record they name was already stored then. A seal
/// that does not read may have named any chain that still waits for one: they all are.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(super) async fn broken<'a, S: ObjectStore>(
    listed: &Listed<'_, S>,
    keys: &SealKeySet,
    passed: &'a [ChainWork<'a>],
) -> Result<BTreeSet<&'a str>, StoreError> {
    let mut broken = BTreeSet::new();
    let mut waiting: BTreeMap<&str, Waiting<'_>> = passed
        .iter()
        .filter_map(|work| {
            let last_seq = work.checked.last_seq()?;
            let waiting = Waiting {
                work,
                since: since(work),
                last_seq,
            };
            Some((work.checked.chain_id, waiting))
        })
        .collect();
    let Some(first) = waiting.values().filter_map(|chain| chain.since).min() else {
        return Ok(broken);
    };
    for index in listed.first_since(keys, first).await?..listed.numbers.len() {
        if waiting.is_empty() {
            break;
        }
        let seal = listed.read(index).await?;
        if seal.document().is_none() {
            broken.extend(waiting.into_keys());
            break;
        }
        let signed = seal.signature(keys).is_none();
        for (chain_id, seq, hash) in seal.chains() {
            let Some((name, chain)) = waiting.get_key_value(chain_id.as_str()) else {
                continue;
            };
            let (name, last_seq) = (*name, chain.last_seq);
            let matches =
                chain.work.checked.deleted(seq) || (signed && chain.work.agrees(seq, &hash));
            if !matches {
                broken.insert(name);
            }
            if !matches || seq >= last_seq {
                waiting.remove(name);
            }
        }
    }
    Ok(broken)
}

/// The instant before which no record that `work` verified was written: the start of the day of
/// the latest summary, or, without one, the instant in the identifier of the chain, drawn when
/// its replica started (AUD-3.5); or that of a record, when it is earlier.
fn since(work: &ChainWork<'_>) -> Option<UtcTimestamp> {
    let start = match work.latest {
        Some(latest) => Some(latest.period.start()),
        None => RequestId::parse(work.checked.chain_id)
            .ok()
            .map(|chain_id| i128::from(chain_id.unix_milliseconds()) * NANOSECONDS_PER_MILLISECOND)
            .map(UtcTimestamp::from_unix_nanoseconds),
    };
    let records = work.checked.stored().filter_map(fields::time);
    records.chain(start).min()
}

/// The seals of a place, by the numbers it lists, each read when it is needed.
pub(super) struct Listed<'a, S> {
    seals: &'a S,
    numbers: Vec<std::num::NonZeroU64>,
}

impl<'a, S: ObjectStore> Listed<'a, S> {
    /// The seals that the place `seals` has now.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be listed.
    pub(super) async fn of(seals: &'a S) -> Result<Self, StoreError> {
        let prefix = seals_prefix().map_err(|_| StoreError::Unavailable)?;
        let entries = seals.list(Some(&prefix)).await?;
        let mut numbers: Vec<_> = entries
            .iter()
            .filter_map(|entry| number_of(&entry.key))
            .collect();
        numbers.sort_unstable();
        Ok(Self { seals, numbers })
    }

    async fn read(&self, index: usize) -> Result<StoredSeal, StoreError> {
        let number = *self.numbers.get(index).ok_or(StoreError::Unavailable)?;
        let key = seal_key(number).map_err(|_| StoreError::Unavailable)?;
        let stored = self.seals.read(&key).await?;
        Ok(StoredSeal {
            number: number.get(),
            bytes: stored.ok_or(StoreError::Unavailable)?.bytes,
        })
    }

    /// The index of the first seal to read for a record of the instant `first`. A seal whose
    /// signature does not verify proves no instant: the search goes on before it, so it never
    /// passes over a seal it needs.
    async fn first_since(
        &self,
        keys: &SealKeySet,
        first: UtcTimestamp,
    ) -> Result<usize, StoreError> {
        let since = first.unix_nanoseconds().saturating_sub(CLOCK_MARGIN);
        let (mut low, mut high) = (0, self.numbers.len());
        while low < high {
            let middle = low.midpoint(high);
            let seal = self.read(middle).await?;
            let earlier = seal
                .time()
                .is_some_and(|time| time.unix_nanoseconds() < since);
            if earlier && seal.signature(keys).is_none() {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Ok(low)
    }
}
