//! `accipiter.capabilities`: what this Accipiter can do for the identity that asks
//! (`spec/contracts/capabilities.md`).

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::common::{Door, Lane, ResultFormat};
use crate::read::Contract;
use crate::text::NonEmptyText;
use crate::version::{ContractVersion, contract_name};

contract_name!(CapabilitiesContract, "accipiter.capabilities");

/// An `accipiter.capabilities` document. The schema allows additional properties: they are
/// kept in [`Capabilities::additional`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// `contract`.
    pub contract: CapabilitiesContract,
    /// `contract_version`.
    pub contract_version: ContractVersion<1>,
    /// `accipiter_version`.
    pub accipiter_version: NonEmptyText,
    /// `contracts`: the version of each contract, by contract name.
    pub contracts: BTreeMap<String, NonEmptyText>,
    /// `menura_version`.
    pub menura_version: NonEmptyText,
    /// `doors`: the active doors.
    pub doors: Vec<Door>,
    /// `functions`: the functions available to this identity.
    pub functions: Vec<NonEmptyText>,
    /// `lane`.
    pub lane: Lane,
    /// `limits` (LIM-11.1).
    pub limits: Map<String, Value>,
    /// `result_formats`.
    pub result_formats: Vec<ResultFormat>,
    /// `business_time_zone`.
    pub business_time_zone: NonEmptyText,
    /// `client_time_zone_allowed` (SES-3.3).
    pub client_time_zone_allowed: bool,
    /// `max_session_seconds` (SES-3.6): 1 or more.
    pub max_session_seconds: NonZeroU64,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

impl Contract for Capabilities {
    const NAME: &'static str = CapabilitiesContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
