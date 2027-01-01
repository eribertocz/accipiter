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
    /// `usage`: the current consumption of this identity, from the version 1.1.0 of the contract.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// `result_formats`.
    pub result_formats: Vec<ResultFormat>,
    /// `business_time_zone`.
    pub business_time_zone: NonEmptyText,
    /// `client_time_zone_allowed` (SES-3.3).
    pub client_time_zone_allowed: bool,
    /// `max_session_seconds` (SES-3.6): 1 or more.
    pub max_session_seconds: NonZeroU64,
    /// `jobs`: the limits of the jobs of this identity and what it uses of them, from the version
    /// 1.2.0 of the contract; `None` for who cannot create any (DIS-7.1, JOB-1.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs: Option<JobLimits>,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The member `jobs` of the capabilities (JOB-1.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobLimits {
    /// `max_concurrent`: the jobs of this identity that run at once.
    pub max_concurrent: NonZeroU64,
    /// `running`: its jobs that run now.
    pub running: u64,
    /// `max_stored_bytes`: the bytes its results may take.
    pub max_stored_bytes: NonZeroU64,
    /// `stored_bytes`: those they take now.
    pub stored_bytes: u64,
    /// `result_ttl_seconds`: how long a result is kept.
    pub result_ttl_seconds: NonZeroU64,
    /// `max_stored_bytes_total`: the bytes the results of everybody may take.
    pub max_stored_bytes_total: NonZeroU64,
    /// Properties the schema does not name.
    #[serde(flatten)]
    pub additional: Map<String, Value>,
}

/// The member `usage` of the capabilities: what one identity consumes now (LIM-11.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// `requests_last_minute`, on the replica that answers.
    pub requests_last_minute: u64,
    /// `concurrent_requests`, on the replica that answers.
    pub concurrent_requests: u64,
    /// `quota_seconds_used`: the whole seconds of execution of today; `None`, written `null`,
    /// without a quota.
    pub quota_seconds_used: Option<u64>,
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

/// A version of Accipiter: major, minor and patch.
type Release = (u64, u64, u64);

/// The version whose functions this code already serves. The workspace has a lower number until
/// that version is released, and from then on its own number counts.
const SERVING: Release = (0, 7, 0);

/// The version of each `accipiter.*` contract that a function of this version of Accipiter
/// answers or reads, by its name: the member `contracts` of the capabilities (DIS-7.1a).
///
/// # Errors
///
/// [`ValueError`] for a contract whose version is empty.
pub fn contract_versions() -> Result<BTreeMap<String, NonEmptyText>, ValueError> {
    served_at(running()?.max(SERVING))
}

/// The version of the workspace.
fn running() -> Result<Release, ValueError> {
    let part = |text: &str| text.parse().map_err(|_| ValueError::new("a version"));
    Ok((
        part(env!("CARGO_PKG_VERSION_MAJOR"))?,
        part(env!("CARGO_PKG_VERSION_MINOR"))?,
        part(env!("CARGO_PKG_VERSION_PATCH"))?,
    ))
}

/// The contracts a function of `release` answers or reads, each here with the version of
/// Accipiter that first serves it.
fn served_at(release: Release) -> Result<BTreeMap<String, NonEmptyText>, ValueError> {
    [
        since::<ErrorDocument>((0, 2, 0)),
        since::<Request>((0, 3, 0)),
        since::<QueryResult>((0, 3, 0)),
        since::<Receipt>((0, 3, 0)),
        since::<Session>((0, 4, 0)),
        since::<AuditRecord>((0, 5, 0)),
        since::<AuditSeal>((0, 5, 0)),
        since::<Capabilities>((0, 7, 0)),
        since::<Catalog>((0, 7, 0)),
        since::<Job>((0, 11, 0)),
    ]
    .into_iter()
    .filter(|(first, _, _)| *first <= release)
    .map(|(_, name, version)| Ok((name.to_owned(), version.to_owned().try_into()?)))
    .collect()
}

/// The contract `C`, which `first` serves for the first time: that version, its name and its own
/// version.
const fn since<C: Contract>(first: Release) -> (Release, &'static str, &'static str) {
    (first, C::NAME, C::VERSION)
}

impl Contract for Capabilities {
    const NAME: &'static str = CapabilitiesContract::TEXT;
    const VERSION: &'static str = "1.2.0";
    const MAJOR_VERSION: u64 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dis_7_1a_a_contract_is_stated_from_the_version_that_first_serves_it() {
        let states = |release, name: &str| served_at(release).unwrap().contains_key(name);
        assert!(!states((0, 10, 9), "accipiter.job"));
        assert!(states((0, 11, 0), "accipiter.job"));
        assert!(!states((0, 6, 0), "accipiter.catalog"));
        assert_eq!(served_at((1, 0, 0)).unwrap().len(), 10);
        assert!(running().unwrap() >= (0, 6, 0));
    }
}
