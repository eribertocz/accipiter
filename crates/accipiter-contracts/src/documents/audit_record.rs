//! `accipiter.audit_record`: one record of the audit log (`spec/contracts/audit-record.md`).

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::common::{Door, Lane};
use crate::presence::{Nullable, present};
use crate::read::{Contract, ReadError, invalid};
use crate::text::{NonEmptyText, Sha256Reference, Timestamp, Uuid};
use crate::version::{ContractVersion, contract_name};

contract_name!(AuditRecordContract, "accipiter.audit_record");

/// An `accipiter.audit_record` document. The schema allows additional properties: they are
/// kept in [`AuditRecord::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// `contract`.
    pub contract: AuditRecordContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `chain_id`.
    pub chain_id: NonEmptyText,
    /// `seq`: 1 or more.
    pub seq: NonZeroU64,
    /// `prev_hash`.
    pub prev_hash: Nullable<String>,
    /// `hash`.
    pub hash: Sha256Reference,
    /// `kind`.
    pub kind: AuditKind,
    /// `phase`: required when `kind` is `request`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub phase: Option<Phase>,
    /// `purpose` (AUD-2.1a): required when `kind` is `request`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub purpose: Option<Purpose>,
    /// `time`.
    pub time: Timestamp,
    /// `request_id`: required when `kind` is `request`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub request_id: Option<Uuid>,
    /// `door`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub door: Option<Door>,
    /// `lane`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub lane: Option<Lane>,
    /// `identity`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub identity: Option<Map<String, Value>>,
    /// `scopes`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub scopes: Option<Vec<NonEmptyText>>,
    /// `roles`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub roles: Option<Vec<NonEmptyText>>,
    /// `attribute_names`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub attribute_names: Option<Vec<NonEmptyText>>,
    /// `session_id`: optional, and may be `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_id: Option<Nullable<String>>,
    /// `pinned`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pinned: Option<Map<String, Value>>,
    /// `asked` (AUD-4).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub asked: Option<Map<String, Value>>,
    /// `plan`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan: Option<Map<String, Value>>,
    /// `outcome`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub outcome: Option<Map<String, Value>>,
    /// `timings_ms`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub timings_ms: Option<Map<String, Value>>,
    /// `warnings`: codes of the Menura warnings.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub warnings: Option<Vec<NonEmptyText>>,
    /// `sealed`: the encrypted part.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub sealed: Option<SealedPart>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The kind of an audit record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditKind {
    /// `request`.
    Request,
    /// `admin`.
    Admin,
    /// `audit_read`.
    AuditRead,
    /// `security`.
    Security,
    /// `system`.
    System,
}

/// The phase of a request record: `start` or `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// `start`.
    Start,
    /// `end`.
    End,
}

/// The purpose of a request record (AUD-2.1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// `query`.
    Query,
    /// `discover`.
    Discover,
    /// `warm`.
    Warm,
    /// `rehearsal`.
    Rehearsal,
    /// `repeat`.
    Repeat,
    /// `export_download`.
    ExportDownload,
}

/// `sealed`: the envelope of the encrypted part of a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SealedPart {
    /// `period`.
    pub period: NonEmptyText,
    /// `nonce`.
    pub nonce: NonEmptyText,
    /// `ciphertext`.
    pub ciphertext: NonEmptyText,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

impl Contract for AuditRecord {
    const NAME: &'static str = AuditRecordContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;

    /// The `if` and `then` of the schema: `phase`, `purpose` and `request_id` are required
    /// when `kind` is `request`.
    fn check_conditions(&self) -> Result<(), ReadError> {
        let complete = self.phase.is_some() && self.purpose.is_some() && self.request_id.is_some();
        if self.kind == AuditKind::Request && !complete {
            return Err(invalid::<Self>());
        }
        Ok(())
    }
}
