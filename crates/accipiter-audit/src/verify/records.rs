//! The checks of the records of one chain, in the order of AUD-8.3a: the hash of each record,
//! its `prev_hash`, then consecutive sequence numbers. A chain starts at its latest summary when
//! a period of it was deleted (AUD-9.10).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_ports::{Discrepancy, DiscrepancyKind};

use crate::chain::hash_of;
use crate::fields;
use crate::stored::{StoredChain, Summary};

/// A chain as verification sees it: its records after its latest summary, in order.
pub(super) struct Kept<'a> {
    pub(super) chain: &'a StoredChain,
    pub(super) summary: Option<&'a Summary>,
}

impl Kept<'_> {
    /// Whether `seq` lies inside a deleted period.
    pub(super) fn deleted(&self, seq: u64) -> bool {
        self.summary.is_some_and(|summary| seq <= summary.last_seq)
    }

    /// The records after the summary, each with its sequence number.
    fn records(&self) -> impl Iterator<Item = (u64, &Map<String, Value>)> {
        self.chain
            .records()
            .filter_map(|record| Some((fields::seq(record)?, record)))
            .filter(|(seq, _)| !self.deleted(*seq))
    }

    /// The hash of the record `seq`, as stored.
    pub(super) fn hash_at(&self, seq: u64) -> Option<&str> {
        self.records()
            .find(|(found, _)| *found == seq)
            .and_then(|(_, record)| fields::hash(record))
    }

    fn discrepancy(&self, kind: DiscrepancyKind, seq: u64) -> Discrepancy {
        Discrepancy::Record {
            kind,
            chain_id: self.chain.chain_id.clone(),
            seq,
        }
    }

    /// `record_hash`: an object that does not read as records, a record without a sequence
    /// number, or a record whose `hash` is not its own or that names another chain.
    pub(super) fn record_hash(&self) -> Option<Discrepancy> {
        for group in &self.chain.groups {
            let first = group.first_seq.unwrap_or_default();
            let Some(records) = &group.records else {
                return Some(self.discrepancy(DiscrepancyKind::RecordHash, first));
            };
            for record in records {
                let Some(seq) = fields::seq(record) else {
                    return Some(self.discrepancy(DiscrepancyKind::RecordHash, first));
                };
                if self.deleted(seq) {
                    continue;
                }
                let own = fields::chain_id(record) == Some(self.chain.chain_id.as_str())
                    && hash_of(record).ok().as_deref() == fields::hash(record);
                if !own {
                    return Some(self.discrepancy(DiscrepancyKind::RecordHash, seq));
                }
            }
        }
        None
    }

    /// `chaining`: a record whose `prev_hash` is not the hash of the record before it, when that
    /// record is there (a missing one is a gap). The first record of a chain has a null
    /// `prev_hash`; the first kept after a summary carries `last_seq + 1` and `last_hash`.
    pub(super) fn chaining(&self) -> Option<Discrepancy> {
        let hashes: BTreeMap<u64, Option<&str>> = self
            .records()
            .map(|(seq, record)| (seq, fields::hash(record)))
            .collect();
        let first_kept = hashes.keys().next().copied();
        for (seq, record) in self.records() {
            let prev_hash = record.get("prev_hash");
            let expected: Option<Option<&str>> = match self.summary {
                Some(summary) if Some(seq) == first_kept => {
                    if seq != summary.last_seq.saturating_add(1) {
                        return Some(self.discrepancy(DiscrepancyKind::Chaining, seq));
                    }
                    Some(Some(summary.last_hash.as_str()))
                }
                None if seq == 1 => Some(None),
                _ => seq
                    .checked_sub(1)
                    .and_then(|before| hashes.get(&before).copied()),
            };
            let Some(expected) = expected else { continue };
            let matches = match expected {
                None => prev_hash == Some(&Value::Null),
                Some(hash) => prev_hash.and_then(Value::as_str) == Some(hash),
            };
            if !matches {
                return Some(self.discrepancy(DiscrepancyKind::Chaining, seq));
            }
        }
        None
    }

    /// `sequence_gap`: the first record whose sequence number is not the one after the record
    /// before it, from 1 or from the summary's `last_seq + 1`.
    pub(super) fn sequence_gap(&self) -> Option<Discrepancy> {
        let mut expected = self
            .summary
            .map_or(1, |summary| summary.last_seq.saturating_add(1));
        for (seq, _) in self.records() {
            if seq != expected {
                return Some(self.discrepancy(DiscrepancyKind::SequenceGap, seq));
            }
            expected = seq.saturating_add(1);
        }
        None
    }

    /// Whether the chain has records and its last record is not its final record (AUD-6.4). A
    /// chain whose every record expired is not open.
    pub(super) fn is_open(&self) -> bool {
        self.chain.groups.last().is_some_and(|group| {
            !group
                .records
                .as_ref()
                .and_then(|records| records.last())
                .is_some_and(fields::is_final)
        })
    }
}
