//! `accipiter.capabilities`: what this Accipiter can do for the identity that asks
//! (`spec/contracts/capabilities.md`).

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::audit_record::AuditRecord;
use super::audit_seal::AuditSeal;
use super::catalog::Catalog;
use super::error::ErrorDocument;
use super::job::Job;
use super::receipt::Receipt;
use super::request::Request;
use super::result::QueryResult;
use super::session::Session;
use crate::common::{Door, Lane, ResultFormat};
use crate::read::Contract;
use crate::text::{NonEmptyText, ValueError};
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

impl Capabilities {
    /// The `contract_version` this version of Accipiter writes.
    #[must_use]
    pub fn written_version() -> ContractVersion<1> {
        ContractVersion::fixed(<Self as Contract>::VERSION)
    }
}

/// The version of each `accipiter.*` contract in this version of Accipiter, by its name: the
/// member `contracts` of the capabilities.
///
/// # Errors
///
/// [`ValueError`] for a contract whose version is empty.
pub fn contract_versions() -> Result<BTreeMap<String, NonEmptyText>, ValueError> {
    [
        version::<AuditRecord>(),
        version::<AuditSeal>(),
        version::<Capabilities>(),
        version::<Catalog>(),
        version::<ErrorDocument>(),
        version::<Job>(),
        version::<QueryResult>(),
        version::<Receipt>(),
        version::<Request>(),
        version::<Session>(),
    ]
    .into_iter()
    .map(|(name, version)| Ok((name.to_owned(), version.to_owned().try_into()?)))
    .collect()
}

/// The name and the version of the contract `C`.
const fn version<C: Contract>() -> (&'static str, &'static str) {
    (C::NAME, C::VERSION)
}

impl Contract for Capabilities {
    const NAME: &'static str = CapabilitiesContract::TEXT;
    const VERSION: &'static str = "1.0.0";
    const MAJOR_VERSION: u64 = 1;
}
