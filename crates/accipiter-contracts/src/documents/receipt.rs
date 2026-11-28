//! `accipiter.receipt`: the user-level receipt before it is signed
//! (`spec/contracts/receipt.md`).

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::{Nullable, UniqueItems, present};
use crate::read::Contract;
use crate::text::{NonEmptyText, ResultFingerprint, Sha256Reference, Timestamp, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(ReceiptContract, "accipiter.receipt");

/// An `accipiter.receipt` document. The schema allows additional properties: they are kept in
/// [`Receipt::additional`]. It carries no signature: the signature is the JWS around it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    /// `contract`.
    pub contract: ReceiptContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `receipt_id`.
    pub receipt_id: Uuid,
    /// `session_id`: optional, and may be `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_id: Option<Nullable<String>>,
    /// `computed_at`.
    pub computed_at: Timestamp,
    /// `delivered_at`.
    pub delivered_at: Timestamp,
    /// `cache`.
    pub cache: bool,
    /// `model`.
    pub model: NonEmptyText,
    /// `manifest_id`.
    pub manifest_id: NonEmptyText,
    /// `data_versions_hash`.
    pub data_versions_hash: Sha256Reference,
    /// `reference_time`.
    pub reference_time: Timestamp,
    /// `time_zone`.
    pub time_zone: NonEmptyText,
    /// `confidence` (RCP-2.4).
    pub confidence: Confidence,
    /// `notices` (RCP-2.5).
    pub notices: UniqueItems<Notice>,
    /// `freshness`.
    pub freshness: Freshness,
    /// `repeatable_until`.
    pub repeatable_until: Nullable<Timestamp>,
    /// `columns`.
    pub columns: Vec<ReceiptColumn>,
    /// `permissions_notice`.
    pub permissions_notice: NonEmptyText,
    /// `result`.
    pub result: ResultSummary,
    /// `engine`.
    pub engine: Engine,
    /// `audit_link`.
    pub audit_link: AuditLink,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The trust status of a receipt (RCP-2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// `verifiable`.
    Verifiable,
    /// `verifiable_with_warnings`.
    VerifiableWithWarnings,
    /// `not_reproducible`.
    NotReproducible,
}

/// A warning of a receipt (RCP-2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    /// `data_stale`.
    DataStale,
    /// `engine_untested_version`.
    EngineUntestedVersion,
    /// `past_session`.
    PastSession,
    /// `live_tables`.
    LiveTables,
}

/// `freshness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Freshness {
    /// `published_at`.
    pub published_at: Timestamp,
    /// `data_as_of`.
    pub data_as_of: Nullable<Timestamp>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// One column of a receipt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReceiptColumn {
    /// `name`.
    pub name: NonEmptyText,
    /// `label`.
    pub label: String,
    /// `description`.
    pub description: String,
    /// `unit`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub unit: Option<String>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// `result`: the size and the fingerprint of the result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultSummary {
    /// `rows`: from 0 to 2^32 − 1.
    pub rows: u32,
    /// `fingerprint`.
    pub fingerprint: ResultFingerprint,
    /// `page_fingerprint`: optional, and may be `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub page_fingerprint: Option<Nullable<String>>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// `engine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Engine {
    /// `dialect`.
    pub dialect: Dialect,
    /// `version`.
    pub version: NonEmptyText,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The dialect of the engine that computed the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// `duckdb`.
    Duckdb,
    /// `clickhouse`.
    Clickhouse,
}

/// `audit_link`: the audit record of the delivery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditLink {
    /// `chain_id`.
    pub chain_id: NonEmptyText,
    /// `seq`: 1 or more.
    pub seq: NonZeroU64,
    /// `hash`.
    pub hash: Sha256Reference,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

impl Contract for Receipt {
    const NAME: &'static str = ReceiptContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
