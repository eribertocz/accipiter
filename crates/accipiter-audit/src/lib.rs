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
//! a credential, a key or the SQL (AUD-1.4, AUD-3.3). The values of a request and of its security
//! context are written only in the sealed part of its start record (AUD-3.2), encrypted with
//! AES-256-GCM under the key of its period, a UTC day (AUD-5.1). Period keys are drawn from the
//! randomness port, wrapped with the master key `audit.sealed_key` ([`Sealing`]) and stored at
//! `audit-keys/<period>.json` only if absent, so every replica uses the same key for a period
//! (AUD-5.2a). The sealed part names its record, `<chain_id>:<seq>`, as associated data, and the
//! hash of the record covers its ciphertext (AUD-5.2b, AUD-5.4). No reading function returns it
//! (AUD-5.3).
//!
//! Rejections by the brake and by the per-minute limits are counted per origin, code and UTC
//! minute ([`AuditLog::count_rejection`]) and written as one record once the minute ends
//! (AUD-2.3, module `floods`). On an orderly shutdown, [`AuditLog::close`] writes the minute in
//! progress, then the final record of the chain (AUD-6.4).
//! The [`Sealer`] stores the seals of every chain in the seals place (AUD-7, module `seal`).
//! After each seal, a [`SealFollower`] asks the declared services for its time stamp and
//! writes the seals to their copy, apart from sealing (AUD-7.5, AUD-7.8, OPS-2.12, modules
//! `timestamp` and `follow`).
//!
//! [`AuditReading`] reads the log for search, "my queries" and usage statistics (AUD-8.1a,
//! AUD-8.2a, AUD-8.5a) and verifies it (AUD-8.3a); with the master key it also gives the records of
//! a kept request and decrypts the sealed part of its start record, for the detailed levels of a
//! receipt and the comparison of two requests only (RCP-5.2a, RCP-6.7a, AUD-5.3); [`verify_places`] verifies with only the
//! stores and a set of public keys, as `accipiter audit verify` does (AUD-8.4a). Each replica
//! writes its public seal key with [`publish_seal_key`] (AUD-8.3b). [`Expiry`] removes expired
//! days, one at a time, through the durable place opened for the expiry (AUD-9): it verifies the
//! records of a day before it deletes them (AUD-9.9a) and leaves a summary signed with the seal
//! signing key in their place (AUD-9.3a, module `summary`).
//! [`durable_form`] and [`seals_form`] check the form of a stored object alone (ADM-10.9).
//!
//! The settings of group commit take only values within their ranges, and default to 5 ms, 256
//! records and 2,000 ms (AUD-6.3, AUD-6.6):
//!
//! ```
//! use accipiter_audit::GroupCommit;
//!
//! assert_eq!(GroupCommit::new(5, 256, 2_000), Some(GroupCommit::default()));
//! assert_eq!(GroupCommit::new(101, 256, 2_000), None);
//! assert_eq!(GroupCommit::default().max_records().get(), 256);
//! ```

#![forbid(unsafe_code)]

mod chain;
mod confirmed;
mod cursor;
mod expiry;
mod fields;
mod floods;
mod follow;
mod form;
mod forward;
mod group;
mod history;
mod kept_start;
mod log;
mod monitor;
mod period_keys;
mod reader;
mod reading;
mod record;
mod seal;
mod sealing;
mod search;
mod settings;
mod stored;
mod summary;
mod time;
mod timestamp;
mod verify;
mod writer;

pub use accipiter_ports::{
    AdminAction, Asked, AskedFilter, AuditError, AuditEvent, AuditWait, CancelledBy, FilterValue,
    Form, GroupedRejection, Pinned, Plan, RecordedIdentity, RejectionOrigin, RequestContext,
    RequestEnd, RequestStart, ResultSummary, SealedContent, SecurityContext, SecurityRecord,
    SessionEnd, Status, SystemAction, SystemEvent, SystemWait,
};
pub use confirmed::{ConfirmedRecord, chains, records_after, search_json};
pub use expiry::{EXPIRY_INTERVAL, Expiry, ExpiryRound, ExpirySeals};
pub use follow::{
    FollowRound, SEAL_COPY_FAILED_ALARM, SEAL_TIMESTAMP_FAILED_ALARM, SealFollower, SealNotice,
};
pub use form::{durable_form, seals_form};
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
pub use sealing::{KEY_LENGTH, MasterKey, Sealing};
pub use settings::{CONFIRM_TIMEOUT_MS, GROUP_COMMIT_MS, GROUP_MAX_RECORDS, GroupCommit};
pub use timestamp::{
    CertificateRejected, DeclaredService, ExchangeFailed, PinnedCertificate, Refusal, ServiceName,
    TimestampAuthority, TimestampExchange,
};
pub use verify::{SealCopy, VerifySources, verify_installation, verify_places};
