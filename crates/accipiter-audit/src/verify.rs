//! Verification of the audit log (AUD-8.3, AUD-8.3a, AUD-9.10): it reads the chains and the seals
//! and runs the checks in their order; the first failure is the answer. It needs only the stores
//! and a set of public keys: no secret.
//!
//! Every summary of the expiry is checked first, whatever the range: an object of their place that
//! is not a valid one is the discrepancy `summary_signature` (AUD-9.3a). Then it covers every chain
//! with a record whose instant is in the range, whole, every chain with an object that does not
//! read as a group, and every seal whose `time` is in the range
//! or that names one of those chains, with the chains it names.
//! A chain whose last record is not its final record is open (AUD-6.4): reported, not a
//! discrepancy. With `[storage.seals_copy]`, each seal is compared with its copy (OPS-2.12);
//! the time stamps of the declared services are reported apart (AUD-7.8).

mod copies;
mod records;
mod seals;
mod stamps;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use accipiter_ports::{
    AuditRange, ObjectStore, StoreError, TimestampReport, UtcTimestamp, Verification,
};

use crate::fields;
use crate::seal::{SealKeySet, number_of, seals_prefix};
use crate::stored::{self, StoredChain};
use crate::summary::{self, Summaries};
use crate::timestamp::DeclaredService;
use copies::CopiedSeals;
pub(crate) use records::{Kept, continues};
pub(crate) use seals::StoredSeal;

/// The copy of the seals as verification reads it (OPS-2.12): the place, the reader's clock and
/// `audit.seal_interval_seconds`.
#[derive(Debug, Clone, Copy)]
pub struct SealCopy<'a, Q: ?Sized> {
    /// The copy place.
    pub place: &'a Q,
    /// The reader's clock, now.
    pub now: UtcTimestamp,
    /// `audit.seal_interval_seconds`.
    pub interval: Duration,
}

/// What verification reads besides the durable and seals places: the copy of the seals, when
/// declared, and the time-stamp services (AUD-8.3a, AUD-8.4a).
#[derive(Debug, Clone, Copy)]
pub struct VerifySources<'a, Q: ?Sized> {
    /// The copy, `None` without `[storage.seals_copy]`.
    pub copy: Option<SealCopy<'a, Q>>,
    /// The services of `[[audit.timestamps]]`.
    pub services: &'a [DeclaredService],
}

/// Every seal of the seals place `seals`, by number.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(crate) async fn stored_seals<S: ObjectStore + ?Sized>(
    seals: &S,
) -> Result<BTreeMap<u64, StoredSeal>, StoreError> {
    let prefix = seals_prefix().map_err(|_| StoreError::Unavailable)?;
    let mut found = BTreeMap::new();
    for entry in seals.list(Some(&prefix)).await? {
        let Some(number) = number_of(&entry.key) else {
            continue;
        };
        let stored = seals
            .read(&entry.key)
            .await?
            .ok_or(StoreError::Unavailable)?;
        found.insert(
            number.get(),
            StoredSeal {
                number: number.get(),
                bytes: stored.bytes,
            },
        );
    }
    Ok(found)
}

/// Verifies the chains of `durable` and the seals of `seals` that `range` covers, with the
/// public keys of `keys` (AUD-8.3a), without a copy and without time-stamp services.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when a place cannot be read.
pub async fn verify_places<D: ObjectStore + ?Sized, S: ObjectStore + ?Sized>(
    durable: &D,
    seals: &S,
    keys: &SealKeySet,
    range: &AuditRange,
) -> Result<Verification, StoreError> {
    let sources: VerifySources<'_, S> = VerifySources {
        copy: None,
        services: &[],
    };
    verify_installation(durable, seals, &sources, keys, range).await
}

/// Verifies as [`verify_places`] does, comparing each seal with the copy of `sources` and
/// reporting the time stamps of its services (AUD-8.3a, OPS-2.12, AUD-7.8).
///
/// # Errors
///
/// [`StoreError::Unavailable`] when a place cannot be read.
pub async fn verify_installation<
    D: ObjectStore + ?Sized,
    S: ObjectStore + ?Sized,
    Q: ObjectStore + ?Sized,
>(
    durable: &D,
    seals: &S,
    sources: &VerifySources<'_, Q>,
    keys: &SealKeySet,
    range: &AuditRange,
) -> Result<Verification, StoreError> {
    let mut chains = stored::chains(durable).await?;
    let summaries = summary::read_all(durable, &summary::listed(durable).await?, keys).await?;
    for chain_id in summaries.latest.keys() {
        if !chains.iter().any(|chain| chain.chain_id == *chain_id) {
            chains.push(StoredChain {
                chain_id: chain_id.clone(),
                groups: Vec::new(),
            });
        }
    }
    let in_place = stored_seals(seals).await?;
    let copied = match &sources.copy {
        Some(copy) => Some(CopiedSeals {
            seals: stored_seals(copy.place).await?,
            now: copy.now,
            interval: copy.interval,
        }),
        None => None,
    };
    let stamps = if sources.services.is_empty() {
        BTreeMap::new()
    } else {
        stamps::stored_stamps(seals).await?
    };
    let kept = kept_chains(&chains, &summaries);
    let read = ReadSeals {
        stored: &in_place,
        copied: copied.as_ref(),
    };
    let (mut verification, selected) = verify(&kept, &read, keys, range);
    verification.discrepancy = summaries.discrepancy.or(verification.discrepancy);
    verification.timestamps = stamps::report(&selected, sources.services, &stamps);
    Ok(verification)
}

/// Each chain of `chains` after its latest summary (AUD-9.10), by `chain_id`.
fn kept_chains<'a>(
    chains: &'a [StoredChain],
    summaries: &'a Summaries,
) -> BTreeMap<&'a str, Kept<'a>> {
    chains
        .iter()
        .map(|chain| {
            let name = chain.chain_id.as_str();
            let summary = summaries.latest.get(name);
            (name, Kept::new(name, &chain.groups, summary))
        })
        .collect()
}

/// The seals of the seals place, and of its copy when declared.
struct ReadSeals<'a> {
    stored: &'a BTreeMap<u64, StoredSeal>,
    copied: Option<&'a CopiedSeals>,
}

/// The answer of AUD-8.3a over the chains `kept` and the seals `read`, a seal missing from the
/// seals place read from the copy, with the seals it verified.
fn verify(
    kept: &BTreeMap<&str, Kept<'_>>,
    read: &ReadSeals<'_>,
    keys: &SealKeySet,
    range: &AuditRange,
) -> (Verification, Vec<StoredSeal>) {
    let merged;
    let all_seals = match read.copied {
        Some(copied) => {
            merged = copied.merged(read.stored);
            &merged
        }
        None => read.stored,
    };
    let (selected, verified) = select(kept, all_seals, range);
    let chains: Vec<&Kept<'_>> = verified.iter().filter_map(|name| kept.get(name)).collect();
    let discrepancy = chains
        .iter()
        .find_map(|chain| chain.record_hash())
        .or_else(|| chains.iter().find_map(|chain| chain.chaining()))
        .or_else(|| chains.iter().find_map(|chain| chain.sequence_gap()))
        .or_else(|| selected.iter().find_map(|seal| seal.signature(keys)))
        .or_else(|| selected.iter().find_map(|seal| seal.chaining(all_seals)))
        .or_else(|| {
            let copied = read.copied?;
            selected
                .iter()
                .find_map(|seal| copied.discrepancy(seal.number, read.stored))
        })
        .or_else(|| selected.iter().find_map(|seal| seal.mismatch(kept)));
    let open_chains = chains
        .iter()
        .filter(|chain| chain.is_open())
        .map(|chain| chain.chain_id.to_owned())
        .collect();
    let verification = Verification {
        discrepancy,
        open_chains,
        timestamps: TimestampReport::default(),
    };
    (verification, selected.into_iter().cloned().collect())
}

/// The seals to verify: those whose `time` is in `range` or that name a chain it covers; and the
/// chains to verify: the covered ones and every chain those seals name. The range covers each chain
/// with a record in it and, whatever it is, each chain with an object that does not read as a
/// group, because nobody can tell its instants (AUD-8.3).
fn select<'k, 's>(
    kept: &'k BTreeMap<&str, Kept<'_>>,
    all_seals: &'s BTreeMap<u64, StoredSeal>,
    range: &AuditRange,
) -> (Vec<&'s StoredSeal>, BTreeSet<&'k str>) {
    let in_range: BTreeSet<&str> = kept
        .values()
        .filter(|chain| chain.is_unreadable() || has_record_in(chain, range))
        .map(|chain| chain.chain_id)
        .collect();
    let selected: Vec<&StoredSeal> = all_seals
        .values()
        .filter(|seal| {
            seal.time().is_some_and(|time| range.contains(time))
                || seal
                    .chains()
                    .iter()
                    .any(|(chain_id, _, _)| in_range.contains(chain_id.as_str()))
        })
        .collect();
    let mut verified = in_range.clone();
    for seal in &selected {
        for (chain_id, _, _) in seal.chains() {
            if let Some((name, _)) = kept.get_key_value(chain_id.as_str()) {
                verified.insert(name);
            }
        }
    }
    (selected, verified)
}

/// Whether `chain` has a record whose instant is in `range`.
fn has_record_in(chain: &Kept<'_>, range: &AuditRange) -> bool {
    chain
        .stored()
        .any(|record| fields::time(record).is_some_and(|time| range.contains(time)))
}
