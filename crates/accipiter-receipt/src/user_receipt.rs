//! The user-level receipt (RCP-2), as the `accipiter.receipt` contract states it.
//!
//! [`ReceiptInputs`] names everything RCP-2.1 lists and nothing else: it has no field for a value,
//! a token, a ticket, a credential, an identity, a role, an attribute, the SQL, a physical name
//! or any other part of the Menura plan, so no receipt can hold one (RCP-1.3, RCP-1.4).
//! [`user_receipt`] computes from the tables read the hash of their versions, the warnings, the
//! trust status, the freshness and the repeat validity (RCP-2.3 to RCP-2.8).

pub(crate) mod trust;

use std::num::NonZeroU64;

use accipiter_contracts::documents::receipt::{
    AuditLink, Confidence, Dialect, Engine, Freshness, Notice, Receipt, ReceiptColumn,
    ReceiptContract, ResultSummary,
};
use accipiter_contracts::{
    ContractVersion, NonEmptyText, Nullable, RequestId, Sha256Reference, Timestamp, UniqueItems,
    Uuid,
};
use accipiter_ports::UtcTimestamp;
use serde_json::Map;

use crate::error::ReceiptError;
use crate::fingerprint::ResultFingerprint;
use crate::time::utc_microseconds;

pub use trust::{TableRead, data_versions_hash};

/// The version of `accipiter.receipt` this crate writes.
const CONTRACT_VERSION: &str = "1.1.0";

/// The permissions notice of every receipt (RCP-2.7).
pub const PERMISSIONS_NOTICE: &str = "This result reflects your access permissions.";

/// The data publication a result was read from (RCP-2.3, RCP-2.5a, RCP-2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// The `manifest_id` of the publication.
    pub manifest_id: NonEmptyText,
    /// The `published_at` of its manifest.
    pub published_at: Timestamp,
    /// The `readable_until` of its manifest.
    pub readable_until: UtcTimestamp,
}

/// The session of the request, if it presented a ticket (RCP-2.1, RCP-2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptSession {
    /// The session identifier, the `jti` of the ticket.
    pub session_id: Uuid,
    /// Whether it is a session in the past.
    pub past: bool,
}

/// The meaning of one column, from the description of the model the user can see (RCP-2.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnMeaning {
    /// The name of the column.
    pub name: NonEmptyText,
    /// Its label.
    pub label: String,
    /// Its description.
    pub description: String,
}

/// The engine that computed the result, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineVersion {
    /// The dialect of the engine.
    pub dialect: Dialect,
    /// Its version.
    pub version: NonEmptyText,
}

/// The start record of the request in the audit log (RCP-2.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRecord {
    /// The `chain_id` of the chain that holds it.
    pub chain_id: NonEmptyText,
    /// Its sequence number.
    pub seq: NonZeroU64,
    /// Its hash.
    pub hash: Sha256Reference,
}

/// What a user-level receipt is built from (RCP-2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptInputs {
    /// The `request_id` of the request, which identifies the receipt (RCP-1.6).
    pub request_id: RequestId,
    /// The session of the request, if any.
    pub session: Option<ReceiptSession>,
    /// When the executor delivered the last batch of the result (RCP-2.2).
    pub computed_at: UtcTimestamp,
    /// When this result is delivered (RCP-2.2).
    pub delivered_at: UtcTimestamp,
    /// Whether the result came from the cache (RCP-2.2).
    pub cache: bool,
    /// The model.
    pub model: NonEmptyText,
    /// The pinned publication (REC-5.4).
    pub publication: Publication,
    /// The tables read, each once (RCP-2.3).
    pub tables_read: Vec<TableRead>,
    /// The reference time of the request.
    pub reference_time: Timestamp,
    /// Its time zone.
    pub time_zone: NonEmptyText,
    /// The meaning of each column, in the order of the result (RCP-2.6).
    pub columns: Vec<ColumnMeaning>,
    /// The number of rows of the result.
    pub rows: u32,
    /// The fingerprint of the result (RCP-3).
    pub fingerprint: ResultFingerprint,
    /// The fingerprint of the page that is delivered, when it is one (RCP-3.7).
    pub page_fingerprint: Option<ResultFingerprint>,
    /// The engine that computed it.
    pub engine: EngineVersion,
    /// The start record of the request (RCP-2.9).
    pub start_record: StartRecord,
    /// The end of the retention of the audit log for that record (RCP-2.8).
    pub retention_ends_at: UtcTimestamp,
}

/// The user-level receipt of `inputs` (RCP-2).
///
/// # Errors
///
/// [`ReceiptError::Internal`] when a field cannot be written as its contract requires.
pub fn user_receipt(inputs: ReceiptInputs) -> Result<Receipt, ReceiptError> {
    let Trust {
        data_versions_hash,
        confidence,
        notices,
        repeatable_until,
        data_as_of,
    } = trust(&inputs)?;
    let session_id = inputs.session.map_or(Nullable::Null, |session| {
        Nullable::Value(session.session_id.as_str().to_owned())
    });
    Ok(Receipt {
        contract: ReceiptContract,
        contract_version: ContractVersion::try_from(CONTRACT_VERSION.to_owned())
            .map_err(|_| ReceiptError::Internal)?,
        receipt_id: constrained::<Uuid>(inputs.request_id.to_string())?,
        session_id: Some(session_id),
        computed_at: instant(inputs.computed_at)?,
        delivered_at: instant(inputs.delivered_at)?,
        cache: inputs.cache,
        model: inputs.model,
        manifest_id: inputs.publication.manifest_id,
        data_versions_hash,
        reference_time: inputs.reference_time,
        time_zone: inputs.time_zone,
        confidence,
        notices,
        freshness: Freshness {
            published_at: inputs.publication.published_at,
            data_as_of,
            additional: Map::new(),
        },
        repeatable_until,
        columns: inputs.columns.into_iter().map(column).collect(),
        permissions_notice: constrained(PERMISSIONS_NOTICE.to_owned())?,
        result: result_summary(
            inputs.rows,
            &inputs.fingerprint,
            inputs.page_fingerprint.as_ref(),
        )?,
        engine: Engine {
            dialect: inputs.engine.dialect,
            version: inputs.engine.version,
            additional: Map::new(),
        },
        audit_link: audit_link(inputs.start_record),
        additional: Map::new(),
    })
}

/// What the receipt states of the result: `rows` and `fingerprint` are those of the complete one,
/// and `page` is the fingerprint of the page that is delivered, when it is one (RCP-3.7).
fn result_summary(
    rows: u32,
    fingerprint: &ResultFingerprint,
    page: Option<&ResultFingerprint>,
) -> Result<ResultSummary, ReceiptError> {
    Ok(ResultSummary {
        rows,
        fingerprint: constrained(fingerprint.as_str().to_owned())?,
        page_fingerprint: Some(match page {
            Some(page) => Nullable::Value(constrained(page.as_str().to_owned())?),
            None => Nullable::Null,
        }),
        additional: Map::new(),
    })
}

/// The link to the start record of the request (RCP-2.9).
fn audit_link(start_record: StartRecord) -> AuditLink {
    AuditLink {
        chain_id: start_record.chain_id,
        seq: start_record.seq,
        hash: start_record.hash,
        additional: Map::new(),
    }
}

/// What a receipt states about the data it was computed from (RCP-2.3 to RCP-2.8).
struct Trust {
    data_versions_hash: Sha256Reference,
    confidence: Confidence,
    notices: UniqueItems<Notice>,
    repeatable_until: Nullable<Timestamp>,
    data_as_of: Nullable<Timestamp>,
}

/// The [`Trust`] of `inputs`.
fn trust(inputs: &ReceiptInputs) -> Result<Trust, ReceiptError> {
    let tables = &inputs.tables_read;
    let past = inputs.session.as_ref().is_some_and(|session| session.past);
    let warnings = trust::notices(tables, past, inputs.delivered_at);
    let confidence = trust::confidence(tables, &warnings);
    let readable_until = inputs.publication.readable_until;
    let repeatable_until =
        match trust::repeatable_until(confidence, readable_until, inputs.retention_ends_at) {
            Some(until) => Nullable::Value(instant(until)?),
            None => Nullable::Null,
        };
    Ok(Trust {
        data_versions_hash: data_versions_hash(tables)?,
        confidence,
        notices: warnings.try_into().map_err(|_| ReceiptError::Internal)?,
        repeatable_until,
        data_as_of: trust::oldest_data_as_of(tables),
    })
}

/// The column of a receipt: its name, label and description, and no unit. No column of a
/// receipt has a unit until the Accipiter version that activates the `business` extension,
/// even when the model declares one (RCP-2.6).
fn column(meaning: ColumnMeaning) -> ReceiptColumn {
    ReceiptColumn {
        name: meaning.name,
        label: meaning.label,
        description: meaning.description,
        unit: None,
        additional: Map::new(),
    }
}

fn instant(instant: UtcTimestamp) -> Result<Timestamp, ReceiptError> {
    constrained(utc_microseconds(instant))
}

fn constrained<T: TryFrom<String>>(text: String) -> Result<T, ReceiptError> {
    T::try_from(text).map_err(|_| ReceiptError::Internal)
}
