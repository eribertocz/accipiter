//! Verification of the audit log (AUD-8.3, AUD-8.3a, AUD-9.10): it reads the chains and the seals
//! and runs the checks in their order; the first failure is the answer. It needs only the stores
//! and a set of public keys: no secret.
//!
//! It covers every chain with a record whose instant is in the range, whole, and every seal
//! whose `time` is in the range or that names one of those chains, with the chains it names.
//! A chain whose last record is not its final record is open (AUD-6.4): reported, not a
//! discrepancy.

mod records;
mod seals;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{AuditRange, ObjectStore, StoreError, Verification};

use crate::fields;
use crate::seal::{SealKeySet, number_of, seals_prefix};
use crate::stored::{self, StoredChain};
use records::Kept;
pub(crate) use seals::StoredSeal;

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
/// public keys of `keys` (AUD-8.3a).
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
    let mut chains = stored::chains(durable).await?;
    let summaries = stored::latest_summaries(durable).await?;
    for chain_id in summaries.keys() {
        if !chains.iter().any(|chain| chain.chain_id == *chain_id) {
            chains.push(StoredChain {
                chain_id: chain_id.clone(),
                groups: Vec::new(),
            });
        }
    }
    let all_seals = stored_seals(seals).await?;
    let kept: BTreeMap<&str, Kept<'_>> = chains
        .iter()
        .map(|chain| {
            let summary = summaries.get(&chain.chain_id);
            (chain.chain_id.as_str(), Kept { chain, summary })
        })
        .collect();
    Ok(verify(&kept, &all_seals, keys, range))
}

/// The answer of AUD-8.3a over the chains `kept` and the seals `all_seals`.
fn verify(
    kept: &BTreeMap<&str, Kept<'_>>,
    all_seals: &BTreeMap<u64, StoredSeal>,
    keys: &SealKeySet,
    range: &AuditRange,
) -> Verification {
    let in_range: BTreeSet<&str> = kept
        .values()
        .filter(|chain| has_record_in(chain.chain, range))
        .map(|chain| chain.chain.chain_id.as_str())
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
    let chains: Vec<&Kept<'_>> = verified.iter().filter_map(|name| kept.get(name)).collect();
    let discrepancy = chains
        .iter()
        .find_map(|chain| chain.record_hash())
        .or_else(|| chains.iter().find_map(|chain| chain.chaining()))
        .or_else(|| chains.iter().find_map(|chain| chain.sequence_gap()))
        .or_else(|| selected.iter().find_map(|seal| seal.signature(keys)))
        .or_else(|| selected.iter().find_map(|seal| seal.chaining(all_seals)))
        .or_else(|| selected.iter().find_map(|seal| seal.mismatch(kept)));
    let open_chains = chains
        .iter()
        .filter(|chain| chain.is_open())
        .map(|chain| chain.chain.chain_id.clone())
        .collect();
    Verification {
        discrepancy,
        open_chains,
    }
}

/// Whether `chain` has a record whose instant is in `range`.
fn has_record_in(chain: &StoredChain, range: &AuditRange) -> bool {
    chain
        .records()
        .any(|record| fields::time(record).is_some_and(|time| range.contains(time)))
}
