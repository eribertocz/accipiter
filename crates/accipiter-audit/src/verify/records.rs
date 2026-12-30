//! The checks of the records of one chain, in the order of AUD-8.3a: the hash of each record,
//! its `prev_hash`, then consecutive sequence numbers. A chain starts at its latest summary when
//! a period of it was deleted (AUD-9.10). The expiry runs the same checks over the records it is
//! about to delete (AUD-9.9a).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use accipiter_ports::{Discrepancy, DiscrepancyKind};

use crate::chain::hash_of;
use crate::fields;
use crate::stored::StoredGroup;
use crate::summary::Summary;

/// A chain, or a run of its groups, as verification sees it: its records after its latest
/// summary, in order.
pub(crate) struct Kept<'a> {
    pub(crate) chain_id: &'a str,
    groups: &'a [StoredGroup],
    summary: Option<&'a Summary>,
    /// The stored hash of each record after the summary, by its sequence number.
    hashes: BTreeMap<u64, Option<&'a str>>,
}

impl<'a> Kept<'a> {
    /// The `groups` of the chain `chain_id` that follow `summary`, or start the chain.
    pub(crate) fn new(
        chain_id: &'a str,
        groups: &'a [StoredGroup],
        summary: Option<&'a Summary>,
    ) -> Self {
        let mut kept = Self {
            chain_id,
            groups,
            summary,
            hashes: BTreeMap::new(),
        };
        kept.hashes = kept
            .records()
            .map(|(seq, record)| (seq, fields::hash(record)))
            .collect();
        kept
    }

    /// Whether `seq` lies inside a deleted period.
    pub(crate) fn deleted(&self, seq: u64) -> bool {
        self.summary.is_some_and(|summary| seq <= summary.last_seq)
    }

    /// Every record that reads, those a summary covers included.
    pub(crate) fn stored(&self) -> impl Iterator<Item = &'a Map<String, Value>> {
        self.groups
            .iter()
            .filter_map(|group| group.records.as_ref())
            .flatten()
    }

    /// Whether one of its objects does not read as a group (AUD-6.5).
    pub(super) fn is_unreadable(&self) -> bool {
        self.groups.iter().any(|group| group.records.is_none())
    }

    /// The records after the summary, each with its sequence number.
    fn records(&self) -> impl Iterator<Item = (u64, &'a Map<String, Value>)> {
        self.stored()
            .filter_map(|record| Some((fields::seq(record)?, record)))
            .filter(|(seq, _)| !self.deleted(*seq))
    }

    /// The last sequence number of its records.
    pub(crate) fn last_seq(&self) -> Option<u64> {
        self.hashes.keys().next_back().copied()
    }

    /// Whether the chain has the record `seq` with the hash `hash`, as a seal states. A position
    /// inside a deleted period is not checked against records (AUD-9.10).
    pub(crate) fn holds(&self, seq: u64, hash: &str) -> bool {
        self.deleted(seq) || self.hashes.get(&seq) == Some(&Some(hash))
    }

    /// The first discrepancy of its records, in the order of AUD-8.3a.
    pub(crate) fn discrepancy(&self) -> Option<Discrepancy> {
        self.record_hash()
            .or_else(|| self.chaining())
            .or_else(|| self.sequence_gap())
    }

    fn found(&self, kind: DiscrepancyKind, seq: u64) -> Discrepancy {
        Discrepancy::Record {
            kind,
            chain_id: self.chain_id.to_owned(),
            seq,
        }
    }

    /// `record_hash`: an object that does not read as records, a record without a sequence
    /// number, or a record whose `hash` is not its own or that names another chain.
    pub(super) fn record_hash(&self) -> Option<Discrepancy> {
        for group in self.groups {
            let first = group.first_seq.unwrap_or_default();
            let Some(records) = &group.records else {
                return Some(self.found(DiscrepancyKind::RecordHash, first));
            };
            for record in records {
                let Some(seq) = fields::seq(record) else {
                    return Some(self.found(DiscrepancyKind::RecordHash, first));
                };
                if self.deleted(seq) {
                    continue;
                }
                let own = fields::chain_id(record) == Some(self.chain_id)
                    && hash_of(record).ok().as_deref() == fields::hash(record);
                if !own {
                    return Some(self.found(DiscrepancyKind::RecordHash, seq));
                }
            }
        }
        None
    }

    /// `chaining`: a record whose `prev_hash` is not the hash of the record before it, when that
    /// record is there (a missing one is a gap). The first record of a chain has a null
    /// `prev_hash`; the first kept after a summary carries `last_seq + 1` and `last_hash`.
    pub(super) fn chaining(&self) -> Option<Discrepancy> {
        let first_kept = self.hashes.keys().next().copied();
        for (seq, record) in self.records() {
            let continued = match self.summary {
                Some(summary) if Some(seq) == first_kept => {
                    continues(record, summary.last_seq, Some(&summary.last_hash))
                }
                None if seq == 1 => record.get("prev_hash") == Some(&Value::Null),
                _ => seq
                    .checked_sub(1)
                    .and_then(|before| Some((before, *self.hashes.get(&before)?)))
                    .is_none_or(|(before, hash)| continues(record, before, hash)),
            };
            if !continued {
                return Some(self.found(DiscrepancyKind::Chaining, seq));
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
                return Some(self.found(DiscrepancyKind::SequenceGap, seq));
            }
            expected = seq.saturating_add(1);
        }
        None
    }

    /// Whether the chain has records and its last record is not its final record (AUD-6.4). A
    /// chain whose every record expired is not open.
    pub(super) fn is_open(&self) -> bool {
        self.groups.last().is_some_and(|group| {
            !group
                .records
                .as_ref()
                .and_then(|records| records.last())
                .is_some_and(fields::is_final)
        })
    }
}

/// Whether `record` is the one after the record `last_seq`, whose hash is `last_hash`: it carries
/// `last_seq + 1` and that hash as `prev_hash` (AUD-6.2, AUD-9.10).
pub(crate) fn continues(
    record: &Map<String, Value>,
    last_seq: u64,
    last_hash: Option<&str>,
) -> bool {
    let prev_hash = match record.get("prev_hash") {
        Some(Value::Null) => Some(None),
        Some(Value::String(hash)) => Some(Some(hash.as_str())),
        _ => None,
    };
    fields::seq(record) == last_seq.checked_add(1) && prev_hash == Some(last_hash)
}
