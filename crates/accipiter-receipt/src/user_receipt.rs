//! The user-level receipt (RCP-2), as the `accipiter.receipt` contract states it.
//!
//! [`ReceiptInputs`] names everything RCP-2.1 lists and nothing else: it has no field for a value,
//! a token, a ticket, a credential, an identity, a role, an attribute, the SQL, a physical name
//! or any other part of the Menura plan, so no receipt can hold one (RCP-1.3, RCP-1.4).
//! [`user_receipt`] fills the fields that RCP-2.10 fixes for 0.3.0.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::num::NonZeroU64;

use accipiter_contracts::canonical::to_canonical_json;
use accipiter_contracts::documents::receipt::{
    AuditLink, Confidence, Dialect, Engine, Freshness, Notice, Receipt, ReceiptColumn,
    ReceiptContract, ResultSummary,
};
use accipiter_contracts::{
    ContractVersion, NonEmptyText, Nullable, RequestId, Sha256Reference, Timestamp, Uuid,
};
use accipiter_ports::UtcTimestamp;
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

use crate::error::ReceiptError;
use crate::fingerprint::ResultFingerprint;
use crate::time::utc_microseconds;

/// The version of `accipiter.receipt` this crate writes.
const CONTRACT_VERSION: &str = "1.0.0";

/// The permissions notice of every receipt (RCP-2.7).
pub const PERMISSIONS_NOTICE: &str = "This result reflects your access permissions.";

/// The data publication a result was read from (RCP-2.3, RCP-2.5a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// The `manifest_id` of the publication.
    pub manifest_id: NonEmptyText,
    /// The `published_at` of its manifest.
    pub published_at: Timestamp,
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

/// What a user-level receipt is built from (RCP-2.1), in 0.3.0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptInputs {
    /// The `request_id` of the request, which identifies the receipt (RCP-1.6).
    pub request_id: RequestId,
    /// When the executor delivered the last batch of the result (RCP-2.2).
    pub computed_at: UtcTimestamp,
    /// When this result is delivered (RCP-2.2).
    pub delivered_at: UtcTimestamp,
    /// Whether the result came from the cache (RCP-2.2).
    pub cache: bool,
    /// The model.
    pub model: NonEmptyText,
    /// The publication adopted at start-up (RCP-2.10).
    pub publication: Publication,
    /// The logical names of the tables read, each once (RCP-2.10).
    pub tables_read: BTreeSet<NonEmptyText>,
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
    /// The engine that computed it.
    pub engine: EngineVersion,
    /// The start record of the request (RCP-2.9).
    pub start_record: StartRecord,
}

/// The user-level receipt of `inputs`, with the values RCP-2.10 fixes for 0.3.0.
///
/// # Errors
///
/// [`ReceiptError::Internal`] when a field cannot be written as its contract requires.
pub fn user_receipt(inputs: ReceiptInputs) -> Result<Receipt, ReceiptError> {
    let data_versions_hash = data_versions_hash(&inputs.tables_read)?;
    let notices = vec![Notice::LiveTables]
        .try_into()
        .map_err(|_| ReceiptError::Internal)?;
    Ok(Receipt {
        contract: ReceiptContract,
        contract_version: ContractVersion::try_from(CONTRACT_VERSION.to_owned())
            .map_err(|_| ReceiptError::Internal)?,
        receipt_id: constrained::<Uuid>(inputs.request_id.to_string())?,
        session_id: Some(Nullable::Null),
        computed_at: instant(inputs.computed_at)?,
        delivered_at: instant(inputs.delivered_at)?,
        cache: inputs.cache,
        model: inputs.model,
        manifest_id: inputs.publication.manifest_id,
        data_versions_hash,
        reference_time: inputs.reference_time,
        time_zone: inputs.time_zone,
        confidence: Confidence::NotReproducible,
        notices,
        freshness: Freshness {
            published_at: inputs.publication.published_at,
            data_as_of: Nullable::Null,
            additional: Map::new(),
        },
        repeatable_until: Nullable::Null,
        columns: inputs.columns.into_iter().map(column).collect(),
        permissions_notice: constrained(PERMISSIONS_NOTICE.to_owned())?,
        result: ResultSummary {
            rows: inputs.rows,
            fingerprint: constrained(inputs.fingerprint.as_str().to_owned())?,
            page_fingerprint: Some(Nullable::Null),
            additional: Map::new(),
        },
        engine: Engine {
            dialect: inputs.engine.dialect,
            version: inputs.engine.version,
            additional: Map::new(),
        },
        audit_link: AuditLink {
            chain_id: inputs.start_record.chain_id,
            seq: inputs.start_record.seq,
            hash: inputs.start_record.hash,
            additional: Map::new(),
        },
        additional: Map::new(),
    })
}

/// `data_versions_hash` in 0.3.0 (RCP-2.10): `sha256:` and the hexadecimal SHA-256 of the
/// RFC 8785 form of the tables read, sorted, each as `{"table": <name>, "version": null}`.
///
/// # Errors
///
/// [`ReceiptError::Internal`] when the list has no canonical form.
pub fn data_versions_hash(
    tables_read: &BTreeSet<NonEmptyText>,
) -> Result<Sha256Reference, ReceiptError> {
    let list: Vec<Value> = tables_read
        .iter()
        .map(|table| {
            let mut entry = Map::new();
            entry.insert("table".to_owned(), Value::from(table.as_str()));
            entry.insert("version".to_owned(), Value::Null);
            Value::Object(entry)
        })
        .collect();
    let canonical = to_canonical_json(&list).map_err(|_| ReceiptError::Internal)?;
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, canonical.as_bytes()).as_ref() {
        write!(text, "{byte:02x}").map_err(|_| ReceiptError::Internal)?;
    }
    constrained(text)
}

/// The column of a receipt: its name, label and description, and no unit, which no model of
/// Menura 1.2.2 can declare (RCP-2.6).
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
