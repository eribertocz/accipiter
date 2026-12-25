//! What this Accipiter can do for the caller (DIS-7): the configuration in force and the
//! functions its scopes allow. Nothing of the model, and nothing of the installation that the
//! caller has no use for (DIS-7.2, DIS-7.3).

use accipiter_contracts::ValueError;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::capabilities::{
    Capabilities, CapabilitiesContract, contract_versions,
};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::Identity;
use serde_json::Map;

use super::{DiscoverChecked, DiscoverReceived, QueryPath, failures, records};

/// The version of Accipiter, that of the workspace.
const ACCIPITER_VERSION: &str = env!("CARGO_PKG_VERSION");

impl QueryPath {
    /// The capabilities of `identity`, which may call `functions`, for `received`, whose ticket
    /// `check` reads. They need neither an active model nor a publication (DIS-1.8).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::discover`].
    pub async fn capabilities(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        functions: Vec<&'static str>,
        check: impl FnOnce() -> Result<DiscoverChecked<()>, Box<ErrorDocument>>,
    ) -> Result<Capabilities, Box<ErrorDocument>> {
        let request_id = received.request_id();
        self.discover(received, identity, None, check, async |_, ()| {
            self.capabilities_of(identity, functions)
                .map_err(|_| Box::new(failures::code(ErrorCode::Internal, request_id)))
        })
        .await
    }

    /// The document of `identity`, with its `functions` sorted (DIS-7.1a).
    fn capabilities_of(
        &self,
        identity: &Identity,
        mut functions: Vec<&'static str>,
    ) -> Result<Capabilities, ValueError> {
        let installation = &self.components.discover.installation;
        functions.sort_unstable();
        let lane = records::lane(identity).ok_or(ValueError::new("a lane"))?;
        let limits = installation.limits.get(identity.lane.as_str());
        let limits = limits.and_then(|limits| limits.as_object().cloned());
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
            limits: limits.unwrap_or_default(),
            result_formats: vec![ResultFormat::Arrow, ResultFormat::Json],
            business_time_zone: self.components.business_time_zone.clone().try_into()?,
            client_time_zone_allowed: installation.client_time_zone_allowed,
            max_session_seconds: installation.max_session_seconds,
            additional: Map::new(),
        })
    }
}
