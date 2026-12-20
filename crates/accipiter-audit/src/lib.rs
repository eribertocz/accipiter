//! Record, chain, seal, read, verify and expire the audit log.
//!
//! The component records (AUD-1 to AUD-3, profile of AUD-3.5): the other crates hand
//! [`AuditLog`] events ([`AuditEvent`]), and it alone writes them to the durable place through
//! the storage interface of `accipiter-ports` (AUD-1.5, AUD-1.6). Each event becomes one
//! `accipiter.audit_record` document, chained to the previous one by its hash (AUD-6.2). Records
//! are written in groups, one group in flight at a time (AUD-6.3): a group is one object,
//! `audit/<chain_id>/<seq>.json` keyed by its first record, holding the canonical array of its
//! records and written only if absent (AUD-6.5, AUD-1.3). A call returns only once the store
//! confirms the group of its record (AUD-1.1), and at most `audit.confirm_timeout_ms` after the
//! record joined it (AUD-6.6); while the store fails, every call answers `ACC_AUD_UNAVAILABLE`
//! and the component is not ready (AUD-1.2). [`read_chain`] reads a chain back, the single-record
//! objects of 0.3.0 and 0.4.0 as groups of one.
//!
//! Only this component reads the audit log (AUD-1.5). [`records_after`] gives the confirmed
//! records of a chain after a sequence number, each with the JSON that Search returns for it
//! ([`search_json`], AUD-8.1a). A [`Forwarder`] hands them to the security system through an
//! [`AuditDestination`], in order and at least once (AUD-8.6 to AUD-8.9).
//!
//! An event carries names, identifiers and counts only: it has no field for a token, a ticket,
//! a credential, a key, the SQL or a value (AUD-1.4, AUD-3.3).
//!
//! On an orderly shutdown, [`AuditLog::close`] writes the final record of the chain (AUD-6.4).
//! The [`Sealer`] stores the seals of every chain in the seals place (AUD-7, module `seal`).
//!
//! [`AuditReading`] reads the log for search, "my queries" and usage statistics (AUD-8.1a,
//! AUD-8.2a, AUD-8.5a) and verifies it (AUD-8.3a); [`verify_places`] verifies with only the
//! stores and a set of public keys, as `accipiter audit verify` does (AUD-8.4a). Each replica
//! writes its public seal key with [`publish_seal_key`] (AUD-8.3b). [`Expiry`] removes expired
//! days, one at a time, through the durable place opened for the expiry (AUD-9).

#![forbid(unsafe_code)]

mod chain;
mod confirmed;
mod cursor;
mod expiry;
mod fields;
mod forward;
mod group;
mod log;
mod monitor;
mod reader;
mod reading;
mod record;
mod seal;
mod search;
mod settings;
mod stored;
mod time;
mod verify;
mod writer;

pub use accipiter_ports::{
    AdminAction, Asked, AuditError, AuditEvent, AuditWait, CancelledBy, Form, Pinned, Plan,
    RecordedIdentity, RequestContext, RequestEnd, RequestStart, ResultSummary, SessionEnd, Status,
    SystemAction, SystemEvent, SystemWait,
};
pub use confirmed::{ConfirmedRecord, chains, records_after, search_json};
pub use expiry::{EXPIRY_INTERVAL, Expiry, ExpiryRound};
pub use forward::{
    AuditDestination, BatchRefused, DEFAULT_BATCH_MAX_RECORDS, FORWARD_FAILED_ALARM,
    ForwardSettings, ForwardStatus, Forwarder,
};
pub use log::AuditLog;
pub use monitor::AuditMonitor;
pub use reader::AuditReading;
pub use reading::{ChainReadFailure, read_chain};
pub use seal::{
    KeySetRejected, SealKey, SealKeyRejected, SealKeySet, SealRound, SealSettings, Sealer,
    SealingMonitor, publish_seal_key,
};
pub use settings::{CONFIRM_TIMEOUT_MS, GROUP_COMMIT_MS, GROUP_MAX_RECORDS, GroupCommit};
pub use verify::verify_places;
