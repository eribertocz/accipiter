//! Reading the audit log (AUD-8): what a reader asks, what it receives, and the interface the
//! core reads through.
//!
//! `accipiter-audit` implements [`AuditReader`] over the durable and seals places; the core
//! writes the `audit_read` record of each read before it calls the reader (AUD-2.4).

mod answer;
mod filter;
mod instant;
mod request;

pub use answer::{
    AuditReadError, Discrepancy, DiscrepancyKind, MinePage, SearchPage, TimestampEntry,
    TimestampReport, UsageCounts, UsageEntry, Verification,
};
pub use instant::{UtcDay, parse_instant};
pub use request::{
    AuditRange, MineRequest, OutcomeStatus, PAGE_LIMIT_DEFAULT, PAGE_LIMIT_MAX, PageLimit,
    PageRequest, RecordedUser, SearchFilter, SearchRequest, SessionRequests, USAGE_DAYS_MAX,
    UsageDays,
};

use accipiter_contracts::RequestId;

use crate::{AuditLink, PortFuture};

/// The audit log as its readers read it (AUD-8). It never returns the sealed part (AUD-5.3).
pub trait AuditReader: Send + Sync {
    /// A page of the records that match `request` (AUD-8.1a).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::SearchInvalid`] for a cursor it cannot read or given for other filters;
    /// [`AuditReadError::Unavailable`] when the durable place cannot be read.
    fn search<'a>(
        &'a self,
        request: &'a SearchRequest,
    ) -> PortFuture<'a, Result<SearchPage, AuditReadError>>;

    /// A page of the end records of kind `request` of the user of `request` (AUD-8.2a).
    ///
    /// # Errors
    ///
    /// As [`Self::search`].
    fn mine<'a>(
        &'a self,
        request: &'a MineRequest,
    ) -> PortFuture<'a, Result<MinePage, AuditReadError>>;

    /// The usage statistics of `days` (AUD-8.5a).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the durable place cannot be read.
    fn usage<'a>(
        &'a self,
        days: &'a UsageDays,
    ) -> PortFuture<'a, Result<UsageCounts, AuditReadError>>;

    /// The `request_id` of every kept start record of kind `request` of `requests`, once each
    /// and in ascending order (RCP-6.8a). A start record removed by the expiry (AUD-9) is not
    /// listed.
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the durable place cannot be read.
    fn session_requests<'a>(
        &'a self,
        requests: &'a SessionRequests,
    ) -> PortFuture<'a, Result<Vec<RequestId>, AuditReadError>>;

    /// The verification of the chains and seals of `range` (AUD-8.3a), with the public seal keys
    /// of the seals place (AUD-8.3b).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when a place cannot be read.
    fn verify<'a>(
        &'a self,
        range: &'a AuditRange,
    ) -> PortFuture<'a, Result<Verification, AuditReadError>>;
    /// Whether the durable place keeps the start record of kind `request` of the request
    /// `request_id` at the position `link` names, with that `hash` (RCP-6.2a). A record that
    /// expired is not kept (AUD-9).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the durable place cannot be read.
    fn is_kept_start<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<bool, AuditReadError>>;
}
