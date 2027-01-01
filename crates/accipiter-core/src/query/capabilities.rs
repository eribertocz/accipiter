//! What this Accipiter can do for the caller (DIS-7): the configuration in force and the
//! functions its scopes allow. Nothing of the model, and nothing of the installation that the
//! caller has no use for (DIS-7.2, DIS-7.3).

use accipiter_contracts::ValueError;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::capabilities::{
    Capabilities, CapabilitiesContract, Usage, contract_versions,
};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{Consumption, Identity, LimitedUser, UserLimits};
use serde_json::{Map, Value};

use super::{DiscoverChecked, DiscoverReceived, QueryPath, failures, records};

/// The version of Accipiter, that of the workspace.
pub(super) const ACCIPITER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the door that asks offers the caller (DIS-7.1a, MCP-3.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFunctions {
    /// The names of the functions the caller may call.
    pub functions: Vec<&'static str>,
    /// The formats in which a result is delivered.
    pub result_formats: Vec<ResultFormat>,
}

impl QueryPath {
    /// The capabilities of `identity`, to whom the door offers `offered`, for `received`, whose ticket
    /// `check` reads. They need neither an active model nor a publication (DIS-1.8).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::discover`].
    pub async fn capabilities(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        offered: OfferedFunctions,
        check: impl FnOnce() -> Result<DiscoverChecked<()>, Box<ErrorDocument>>,
    ) -> Result<Capabilities, Box<ErrorDocument>> {
        let request_id = received.request_id();
        self.discover(received, identity, None, check, async |_, ()| {
            let jobs = self.job_limits(identity).await;
            let jobs = jobs.map_err(|error| failures::code(error.code(), request_id))?;
            let mut document = self
                .capabilities_of(identity, offered)
                .map_err(|_| failures::code(ErrorCode::Internal, request_id))?;
            document.jobs = jobs;
            Ok(document)
        })
        .await
    }

    /// The document of `identity`, with its functions sorted (DIS-7.1a), its limits and its own
    /// consumption, never that of another (LIM-11.1, LIM-11.3).
    fn capabilities_of(
        &self,
        identity: &Identity,
        offered: OfferedFunctions,
    ) -> Result<Capabilities, ValueError> {
        let OfferedFunctions {
            mut functions,
            result_formats,
        } = offered;
        let installation = &self.components.discover.installation;
        functions.sort_unstable();
        let lane = records::lane(identity).ok_or(ValueError::new("a lane"))?;
        let limits = installation.limits.get(identity.lane.as_str());
        let mut limits = limits
            .and_then(|limits| limits.as_object().cloned())
            .unwrap_or_default();
        let standing = self.components.limits.standing(&LimitedUser::of(identity));
        limits.extend(stated(&standing.limits));
        Ok(Capabilities {
            contract: CapabilitiesContract,
            contract_version: Capabilities::written_version(),
            accipiter_version: ACCIPITER_VERSION.to_owned().try_into()?,
            contracts: contract_versions()?,
            menura_version: installation.menura_version.clone().try_into()?,
            doors: installation.doors.clone(),
            functions: functions
                .into_iter()
                .map(|function| function.to_owned().try_into())
                .collect::<Result<_, _>>()?,
            lane,
            limits,
            usage: Some(usage(&standing.consumption)),
            result_formats,
            business_time_zone: self.components.business_time_zone.clone().try_into()?,
            client_time_zone_allowed: installation.client_time_zone_allowed,
            max_session_seconds: installation.max_session_seconds,
            jobs: None,
            additional: Map::new(),
        })
    }
}

/// The limits of a user, with the names of the configuration (DIS-7.1a, LIM-11.1).
fn stated(limits: &UserLimits) -> [(String, Value); 3] {
    [
        ("requests_per_minute", Some(limits.requests_per_minute)),
        ("concurrent_requests", Some(limits.concurrent_requests)),
        ("daily_quota_seconds", limits.daily_quota_seconds),
    ]
    .map(|(name, limit)| (name.to_owned(), Value::from(limit.map(u64::from))))
}

/// The member `usage` of `consumption`.
fn usage(consumption: &Consumption) -> Usage {
    Usage {
        requests_last_minute: consumption.requests_last_minute,
        concurrent_requests: consumption.concurrent_requests,
        quota_seconds_used: consumption.quota_seconds_used,
        additional: Map::new(),
    }
}
