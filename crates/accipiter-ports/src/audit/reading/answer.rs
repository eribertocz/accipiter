//! What a reader of the audit log receives (AUD-8.1a, AUD-8.2a, AUD-8.3a, AUD-8.5a).

use std::fmt;

use serde_json::{Map, Value};

use accipiter_contracts::codes::ErrorCode;

/// A page of records: each in the form of `contracts/audit-record.md` without `sealed`, and the
/// cursor of the next page when more records match (AUD-8.1a).
#[derive(Debug, Clone, PartialEq)]
pub struct SearchPage {
    /// The records, ordered by `time`, then `chain_id`, then `seq`.
    pub records: Vec<Map<String, Value>>,
    /// `next_cursor`: `None` when no record follows.
    pub next_cursor: Option<String>,
}

/// A page of "my queries": the members AUD-8.2a names of each end record, and the cursor of the
/// next page.
#[derive(Debug, Clone, PartialEq)]
pub struct MinePage {
    /// The entries, in the order of AUD-8.1a.
    pub queries: Vec<Map<String, Value>>,
    /// `next_cursor`: `None` when no record follows.
    pub next_cursor: Option<String>,
}

/// One count of usage statistics: a day, a door and a metric or dimension (AUD-8.5a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEntry {
    /// The UTC day, `YYYY-MM-DD`.
    pub day: String,
    /// The door.
    pub door: String,
    /// The name of the metric or dimension.
    pub name: String,
    /// The end records that asked for it.
    pub requests: u64,
    /// Those among them with `outcome.status = "error"`.
    pub errors: u64,
}

/// Usage statistics (AUD-8.5a): entries sorted by `day`, `door` and `name`, none without
/// requests. No identity, session or filter value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageCounts {
    /// The counts of the metrics.
    pub metrics: Vec<UsageEntry>,
    /// The counts of the dimensions.
    pub dimensions: Vec<UsageEntry>,
}

/// The kind of the first discrepancy, in the order the checks run (AUD-8.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiscrepancyKind {
    /// `summary_signature`: an object of the place of the summaries is not a valid summary
    /// (AUD-9.3a).
    SummarySignature,
    /// `record_hash`: a record's `hash` is not its own.
    RecordHash,
    /// `chaining`: a record's `prev_hash` is not the hash of the record before it.
    Chaining,
    /// `sequence_gap`: the sequence numbers are not consecutive.
    SequenceGap,
    /// `seal_signature`: a seal's signature does not verify with its key.
    SealSignature,
    /// `seal_chaining`: a seal's `prev_seal_hash` is not the hash of the seal before it.
    SealChaining,
    /// `seal_copy_mismatch`: a seal and its copy both exist and their bytes differ (OPS-2.12).
    SealCopyMismatch,
    /// `seal_copy_missing`: the seals place or the copy lacks a seal older than one seal
    /// interval (OPS-2.12).
    SealCopyMissing,
    /// `seal_mismatch`: a chain of a seal has no record with that `seq` and that `hash`.
    SealMismatch,
}

impl DiscrepancyKind {
    /// The name the answer and the command write.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SummarySignature => "summary_signature",
            Self::RecordHash => "record_hash",
            Self::Chaining => "chaining",
            Self::SequenceGap => "sequence_gap",
            Self::SealSignature => "seal_signature",
            Self::SealChaining => "seal_chaining",
            Self::SealCopyMismatch => "seal_copy_mismatch",
            Self::SealCopyMissing => "seal_copy_missing",
            Self::SealMismatch => "seal_mismatch",
        }
    }

    /// Whether it is found on a seal rather than on a record or a summary.
    #[must_use]
    pub const fn is_seal(self) -> bool {
        matches!(
            self,
            Self::SealSignature
                | Self::SealChaining
                | Self::SealCopyMismatch
                | Self::SealCopyMissing
                | Self::SealMismatch
        )
    }
}

/// Where the first discrepancy is: a record, by `chain_id` and `seq`, a summary, by its
/// `chain_id` and `last_seq` (AUD-9.3a), or a seal, by `seal_seq` (AUD-8.3a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discrepancy {
    /// On a record, or on the summary that stands for deleted ones.
    Record {
        /// The kind.
        kind: DiscrepancyKind,
        /// The chain.
        chain_id: String,
        /// The sequence number of the record; of a summary its `last_seq`, 0 when it cannot be
        /// read.
        seq: u64,
    },
    /// On a seal.
    Seal {
        /// The kind.
        kind: DiscrepancyKind,
        /// The seal number.
        seal_seq: u64,
    },
}

impl Discrepancy {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> DiscrepancyKind {
        match self {
            Self::Record { kind, .. } | Self::Seal { kind, .. } => *kind,
        }
    }
}

/// One time stamp of a seal by a service (AUD-8.3a).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimestampEntry {
    /// `seal_seq`: the seal number.
    pub seal_seq: u64,
    /// `service`: the name of the service, the `<service>` part of the `.tsr` name.
    pub service: String,
}

/// `timestamps` of a verification (AUD-8.3a, AUD-7.8): each list sorted by `seal_seq`, then
/// `service`. Neither changes the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimestampReport {
    /// `invalid`: the stored time stamps refused by the checks of AUD-7.7 without the clock
    /// condition.
    pub invalid: Vec<TimestampEntry>,
    /// `missing`: for each seal of the range, each declared service without a stored time
    /// stamp.
    pub missing: Vec<TimestampEntry>,
}

/// The answer of a verification (AUD-8.3a): `intact` or the first discrepancy, with the chains
/// without a final record in ascending order, and the report of the time stamps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    /// The first discrepancy, `None` when intact.
    pub discrepancy: Option<Discrepancy>,
    /// `open_chains`: the chains without a final record (AUD-6.4), ascending.
    pub open_chains: Vec<String>,
    /// `timestamps`: the invalid and missing time stamps (AUD-7.8).
    pub timestamps: TimestampReport,
}

/// Why the audit log could not be read. It carries no record content (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditReadError {
    /// `ACC_AUD_UNAVAILABLE`: a place could not be read, or the `audit_read` record was not
    /// confirmed (AUD-1.2, AUD-2.4).
    Unavailable,
    /// `ACC_AUD_SEARCH_INVALID`: a cursor this replica cannot read, or one given for other
    /// filters (AUD-8.1a).
    SearchInvalid,
    /// `ACC_INTERNAL`: an answer could not be built (ERR-1.9).
    Internal,
}

impl AuditReadError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Unavailable => ErrorCode::AudUnavailable,
            Self::SearchInvalid => ErrorCode::AudSearchInvalid,
            Self::Internal => ErrorCode::Internal,
        }
    }
}

impl fmt::Display for AuditReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code().message())
    }
}

impl std::error::Error for AuditReadError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_3a_the_kinds_keep_the_order_of_the_checks() {
        let kinds = [
            DiscrepancyKind::SummarySignature,
            DiscrepancyKind::RecordHash,
            DiscrepancyKind::Chaining,
            DiscrepancyKind::SequenceGap,
            DiscrepancyKind::SealSignature,
            DiscrepancyKind::SealChaining,
            DiscrepancyKind::SealCopyMismatch,
            DiscrepancyKind::SealCopyMissing,
            DiscrepancyKind::SealMismatch,
        ];
        assert!(kinds.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(
            kinds
                .map(DiscrepancyKind::is_seal)
                .iter()
                .filter(|seal| **seal)
                .count(),
            5
        );
        assert_eq!(
            DiscrepancyKind::SummarySignature.name(),
            "summary_signature"
        );
        assert_eq!(DiscrepancyKind::SealCopyMissing.name(), "seal_copy_missing");
        assert_eq!(DiscrepancyKind::SealMismatch.name(), "seal_mismatch");
        assert_eq!(
            AuditReadError::SearchInvalid.code().text(),
            "ACC_AUD_SEARCH_INVALID"
        );
    }
}
