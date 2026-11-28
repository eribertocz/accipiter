//! `accipiter.audit_seal`: the signed state of the audit chains at one instant
//! (`spec/contracts/audit-seal.md`).

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::presence::{Nullable, present};
use crate::read::Contract;
use crate::text::{NonEmptyText, Sha256Reference, Signature, TimeStampToken, Timestamp};
use crate::version::{ContractVersion, contract_name};

contract_name!(AuditSealContract, "accipiter.audit_seal");

/// An `accipiter.audit_seal` document. The schema allows additional properties: they are kept
/// in [`AuditSeal::additional`]. `Debug` hides the signature and the time-stamp token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditSeal {
    /// `contract`.
    pub contract: AuditSealContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `seal_seq`: 1 or more.
    pub seal_seq: NonZeroU64,
    /// `prev_seal_hash`.
    pub prev_seal_hash: Nullable<String>,
    /// `time`.
    pub time: Timestamp,
    /// `chains`.
    pub chains: Vec<ChainState>,
    /// `kid`: the key of the signature.
    pub kid: NonEmptyText,
    /// `signature`.
    pub signature: Signature,
    /// `tsa_token` (AUD-7.5).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub tsa_token: Option<TimeStampToken>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The state of one chain in a seal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainState {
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

impl Contract for AuditSeal {
    const NAME: &'static str = AuditSealContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
