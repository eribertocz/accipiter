//! One trusted issuer, checked (IDN-2.2).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{IssuerId, Lane, NameError, Scope, UserType};

use super::raw::{RawIssuer, RawSenderConstraint, RawUserType};
use super::{ClaimPath, ConfigurationError, ConfigurationProblem};
use crate::algorithm::{Algorithm, AlgorithmNameError};

/// The largest clock tolerance, in seconds (IDN-3.8).
const MAXIMUM_CLOCK_TOLERANCE_SECONDS: u64 = 300;

/// A trusted issuer, with its checked settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuerSettings {
    pub(crate) id: IssuerId,
    pub(crate) issuer: String,
    pub(crate) user_type: UserType,
    pub(crate) lane: Lane,
    pub(crate) advertise: bool,
    pub(crate) algorithms: BTreeSet<Algorithm>,
    pub(crate) max_scopes: BTreeSet<Scope>,
    pub(crate) clock_tolerance_seconds: u64,
    pub(crate) max_token_lifetime_seconds: u64,
    pub(crate) require_at_jwt: bool,
    pub(crate) scope_claim: String,
    pub(crate) roles_claim: Option<ClaimPath>,
    pub(crate) roles_allow: Option<BTreeSet<String>>,
    pub(crate) roles_map: BTreeMap<String, String>,
    pub(crate) attributes: BTreeMap<String, ClaimPath>,
    pub(crate) machine_clients: BTreeSet<String>,
    pub(crate) jwks_uri: Option<String>,
    pub(crate) audience: String,
}

fn invalid(prefix: &str, key: &str, problem: ConfigurationProblem) -> ConfigurationError {
    ConfigurationError::new(format!("{prefix}.{key}"), problem)
}

fn non_empty(prefix: &str, key: &str, text: &str) -> Result<(), ConfigurationError> {
    if text.is_empty() {
        return Err(invalid(prefix, key, ConfigurationProblem::Empty));
    }
    Ok(())
}

fn issuer_id(prefix: &str, text: String) -> Result<IssuerId, ConfigurationError> {
    IssuerId::new(text).map_err(|error| {
        let problem = match error {
            NameError::Empty => ConfigurationProblem::Empty,
            NameError::TooLong => ConfigurationProblem::IdentifierTooLong,
        };
        invalid(prefix, "id", problem)
    })
}

const fn user_type(raw: RawUserType) -> UserType {
    match raw {
        RawUserType::Internal => UserType::Internal,
        RawUserType::External => UserType::External,
        RawUserType::Machine => UserType::Machine,
    }
}

fn algorithms(
    prefix: &str,
    names: Option<Vec<String>>,
) -> Result<BTreeSet<Algorithm>, ConfigurationError> {
    let Some(names) = names else {
        return Ok(Algorithm::DEFAULT.into_iter().collect());
    };
    names
        .iter()
        .map(|name| {
            Algorithm::from_name(name).map_err(|error| {
                let problem = match error {
                    AlgorithmNameError::Forbidden => ConfigurationProblem::ForbiddenAlgorithm,
                    AlgorithmNameError::Unknown => ConfigurationProblem::UnknownAlgorithm,
                };
                invalid(prefix, "algorithms", problem)
            })
        })
        .collect()
}

fn max_scopes(
    prefix: &str,
    names: &[String],
    user_type: UserType,
) -> Result<BTreeSet<Scope>, ConfigurationError> {
    let mut scopes = BTreeSet::new();
    for name in names {
        let scope = Scope::from_name(name)
            .ok_or_else(|| invalid(prefix, "max_scopes", ConfigurationProblem::UnknownScope))?;
        if user_type == UserType::External && scope.is_privileged() {
            let problem = ConfigurationProblem::PrivilegedScopeInExternalIssuer;
            return Err(invalid(prefix, "max_scopes", problem));
        }
        scopes.insert(scope);
    }
    Ok(scopes)
}

fn claim_path(prefix: &str, key: &str, text: &str) -> Result<ClaimPath, ConfigurationError> {
    ClaimPath::parse(text)
        .ok_or_else(|| invalid(prefix, key, ConfigurationProblem::InvalidClaimPath))
}

fn attributes(
    prefix: &str,
    raw: BTreeMap<String, String>,
) -> Result<BTreeMap<String, ClaimPath>, ConfigurationError> {
    raw.into_iter()
        .map(|(attribute, path)| {
            let key = format!("attributes.{attribute}");
            Ok((attribute, claim_path(prefix, &key, &path)?))
        })
        .collect()
}

fn machine_clients(prefix: &str, raw: &RawIssuer) -> Result<BTreeSet<String>, ConfigurationError> {
    let Some(clients) = &raw.machine_clients else {
        return Ok(BTreeSet::new());
    };
    if raw.user_type == RawUserType::External && !raw.allow_external_machines {
        let problem = ConfigurationProblem::MachineClientsNotAllowed;
        return Err(invalid(prefix, "machine_clients", problem));
    }
    Ok(clients.iter().cloned().collect())
}

fn not_yet_available(prefix: &str, raw: &RawIssuer) -> Result<(), ConfigurationError> {
    let problem = ConfigurationProblem::NotAvailableInThisVersion;
    if raw.sender_constraint != RawSenderConstraint::None {
        return Err(invalid(prefix, "sender_constraint", problem));
    }
    if raw.introspection.is_some() {
        return Err(invalid(prefix, "introspection", problem));
    }
    Ok(())
}

impl IssuerSettings {
    /// Checks one `[[identity.issuers]]` table; `prefix` names it in errors.
    pub(crate) fn from_raw(
        prefix: &str,
        raw: RawIssuer,
        resource: &str,
    ) -> Result<Self, ConfigurationError> {
        let id = issuer_id(prefix, raw.id.clone())?;
        non_empty(prefix, "issuer", &raw.issuer)?;
        let user_type = user_type(raw.user_type);
        let lane = Lane::new(raw.lane.clone())
            .map_err(|_| invalid(prefix, "lane", ConfigurationProblem::Empty))?;
        let algorithms = algorithms(prefix, raw.algorithms.clone())?;
        let max_scopes = max_scopes(prefix, &raw.max_scopes, user_type)?;
        if raw.clock_tolerance_seconds > MAXIMUM_CLOCK_TOLERANCE_SECONDS {
            let problem = ConfigurationProblem::ClockToleranceTooLarge;
            return Err(invalid(prefix, "clock_tolerance_seconds", problem));
        }
        non_empty(prefix, "scope_claim", &raw.scope_claim)?;
        let roles_claim = match &raw.roles_claim {
            Some(path) => Some(claim_path(prefix, "roles_claim", path)?),
            None => None,
        };
        let machine_clients = machine_clients(prefix, &raw)?;
        not_yet_available(prefix, &raw)?;
        Ok(Self {
            id,
            user_type,
            lane,
            algorithms,
            max_scopes,
            roles_claim,
            machine_clients,
            attributes: attributes(prefix, raw.attributes)?,
            audience: raw.expected_audience.unwrap_or_else(|| resource.to_owned()),
            issuer: raw.issuer,
            advertise: raw.advertise,
            clock_tolerance_seconds: raw.clock_tolerance_seconds,
            max_token_lifetime_seconds: raw.max_token_lifetime_seconds,
            require_at_jwt: raw.require_at_jwt,
            scope_claim: raw.scope_claim,
            roles_allow: raw.roles_allow.map(|roles| roles.into_iter().collect()),
            roles_map: raw.roles_map,
            jwks_uri: raw.jwks_uri,
        })
    }

    /// The internal identifier of the issuer.
    #[must_use]
    pub const fn id(&self) -> &IssuerId {
        &self.id
    }

    /// The issuer address, compared exactly with `iss` (IDN-2.3).
    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Whether the issuer is listed in `authorization_servers`.
    #[must_use]
    pub const fn advertise(&self) -> bool {
        self.advertise
    }

    /// The declared `jwks_uri`, used instead of discovery (IDN-2.4).
    #[must_use]
    pub fn jwks_uri(&self) -> Option<&str> {
        self.jwks_uri.as_deref()
    }

    /// The audience a token of this issuer must carry (IDN-3.7).
    #[must_use]
    pub fn audience(&self) -> &str {
        &self.audience
    }
}
