//! One trusted issuer, checked (IDN-2.2).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{IssuerId, Lane, Scope, UserType};

use super::introspection::{IntrospectionSettings, introspection};
use super::raw::{RawIssuer, RawSenderConstraint, RawUserType, SCOPE};
use super::{ClaimPath, ConfigurationError, ConfigurationProblem};
use crate::algorithm::{Algorithm, AlgorithmNameError};
use crate::installation_transport::InstallationTransport;

/// The largest clock tolerance, in seconds (IDN-3.8).
const MAXIMUM_CLOCK_TOLERANCE_SECONDS: u64 = 300;

/// The proof of possession an issuer requires with its tokens (IDN-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SenderConstraint {
    /// No proof: the token alone is enough (IDN-10.2).
    None,
    /// A `DPoP` proof on every request (RFC 9449, IDN-10.3).
    Dpop,
}

/// Where the scopes of a token are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScopeSource {
    /// The one claim `scope_claim` (IDN-6.2).
    Claim(String),
    /// Only what is both in `scope` and in this other claim (IDN-6.2a).
    AlsoIn(String),
}

/// Where the attributes of the identity come from (IDN-7.4, IDN-12.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AttributeMapping {
    /// `[identity.issuers.attributes]`: model attribute to claim path.
    Declared(BTreeMap<String, ClaimPath>),
    /// The test issuer: every top-level claim that is not registered, under its own name.
    Unregistered,
}

/// A claim that marks a machine token when its value begins with a prefix (IDN-8.3), for
/// providers that do not mark it with `sub` equal to `client_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MachineMarker {
    /// `machine_claim`.
    pub(crate) claim: ClaimPath,
    /// `machine_claim_prefix`.
    pub(crate) prefix: String,
}

/// A trusted issuer, with its checked settings.
///
/// An issuer that declares `introspection` has every token checked at its introspection
/// endpoint (IDN-9). Without introspection, a revoked access ends only when the token expires
/// (IDN-9.4).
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
    pub(crate) scopes: ScopeSource,
    pub(crate) roles_claim: Option<ClaimPath>,
    pub(crate) roles_allow: Option<BTreeSet<String>>,
    pub(crate) roles_map: BTreeMap<String, String>,
    pub(crate) attributes: AttributeMapping,
    pub(crate) machine_clients: BTreeSet<String>,
    pub(crate) agent_clients: BTreeSet<String>,
    pub(crate) allow_external_machines: bool,
    pub(crate) machine_marker: Option<MachineMarker>,
    pub(crate) jwks_uri: Option<String>,
    pub(crate) audience: String,
    pub(crate) sender_constraint: SenderConstraint,
    pub(crate) introspection: Option<IntrospectionSettings>,
}

/// The lane of the requests of an external issuer (LIM-2.1).
const EXTERNAL: &str = "external";

/// The lane of the machines and the assistants of a person (LIM-2.1).
const AGENTS: &str = "agents";

fn invalid(prefix: &str, key: &str, problem: ConfigurationProblem) -> ConfigurationError {
    ConfigurationError::new(format!("{prefix}.{key}"), problem)
}

fn issuer_id(prefix: &str, text: String) -> Result<IssuerId, ConfigurationError> {
    IssuerId::new(text).map_err(|_| invalid(prefix, "id", ConfigurationProblem::IdentifierTooLong))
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

fn attributes(raw: BTreeMap<String, String>) -> AttributeMapping {
    AttributeMapping::Declared(
        raw.into_iter()
            .map(|(attribute, path)| (attribute, ClaimPath::new(&path)))
            .collect(),
    )
}

/// The issuer addresses, which the transport of the installation permits (IDN-2.4, IDN-2.4c).
fn addresses(
    prefix: &str,
    raw: &RawIssuer,
    mode: InstallationTransport,
) -> Vec<ConfigurationError> {
    let issuer = Some(raw.issuer.as_str());
    [("issuer", issuer), ("jwks_uri", raw.jwks_uri.as_deref())]
        .into_iter()
        .filter_map(|(key, address)| Some((key, address?)))
        .filter(|(_, address)| !mode.permits(address))
        .map(|(key, _)| invalid(prefix, key, ConfigurationProblem::HttpsRequired))
        .collect()
}

/// The checks of `raw` that build nothing, in the order of the file.
fn checks(prefix: &str, raw: &RawIssuer, mode: InstallationTransport) -> Vec<ConfigurationError> {
    let mut problems = addresses(prefix, raw, mode);
    if raw.clock_tolerance_seconds > MAXIMUM_CLOCK_TOLERANCE_SECONDS {
        let problem = ConfigurationProblem::ClockToleranceTooLarge;
        problems.push(invalid(prefix, "clock_tolerance_seconds", problem));
    }
    problems.extend(machine_clients(prefix, raw).err());
    if raw.user_type == RawUserType::External && raw.agent_clients.is_some() {
        let problem = ConfigurationProblem::AgentClientsNotAllowed;
        problems.push(invalid(prefix, "agent_clients", problem));
    }
    problems.extend(machine_marker(prefix, raw).err());
    problems.extend(sender_constraint(prefix, raw.sender_constraint).err());
    problems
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

/// Where the scopes are read; `scopes_in_both_claims` requires a `scope_claim` other than `scope`
/// (IDN-6.2a).
fn scope_source(prefix: &str, raw: &RawIssuer) -> Result<ScopeSource, ConfigurationError> {
    let claim = raw.scope_claim.clone();
    if !raw.scopes_in_both_claims {
        return Ok(ScopeSource::Claim(claim));
    }
    if claim == SCOPE {
        let problem = ConfigurationProblem::Required;
        return Err(invalid(prefix, "scope_claim", problem));
    }
    Ok(ScopeSource::AlsoIn(claim))
}

/// `machine_claim` and `machine_claim_prefix`, declared together or not at all; one without the
/// other is `required` on the missing key (IDN-8.3, ADM-2.9).
fn machine_marker(
    prefix: &str,
    raw: &RawIssuer,
) -> Result<Option<MachineMarker>, ConfigurationError> {
    match (&raw.machine_claim, &raw.machine_claim_prefix) {
        (None, None) => Ok(None),
        (Some(claim), Some(claim_prefix)) => Ok(Some(MachineMarker {
            claim: ClaimPath::new(claim),
            prefix: claim_prefix.clone(),
        })),
        (Some(_), None) => Err(invalid(
            prefix,
            "machine_claim_prefix",
            ConfigurationProblem::Required,
        )),
        (None, Some(_)) => Err(invalid(
            prefix,
            "machine_claim",
            ConfigurationProblem::Required,
        )),
    }
}

/// The sender constraint; mTLS is out of the MVP, so asking for it is a configuration problem
/// (IDN-10.6, ADM-2.12).
fn sender_constraint(
    prefix: &str,
    raw: RawSenderConstraint,
) -> Result<SenderConstraint, ConfigurationError> {
    match raw {
        RawSenderConstraint::None => Ok(SenderConstraint::None),
        RawSenderConstraint::Dpop => Ok(SenderConstraint::Dpop),
        RawSenderConstraint::Mtls => {
            let problem = ConfigurationProblem::NotAvailableInThisVersion;
            Err(invalid(prefix, "sender_constraint", problem))
        }
    }
}

/// The checked introspection of `raw`, if declared; its problems go to `problems` (IDN-9.5).
fn declared_introspection(
    prefix: &str,
    raw: &mut RawIssuer,
    mode: InstallationTransport,
    problems: &mut Vec<ConfigurationError>,
) -> Option<IntrospectionSettings> {
    let declared = raw.introspection.take()?;
    introspection(prefix, declared, mode)
        .map_err(|mut found| problems.append(&mut found))
        .ok()
}

/// The clients of a list of the configuration, none when it is not declared.
fn clients(declared: Option<Vec<String>>) -> BTreeSet<String> {
    declared.into_iter().flatten().collect()
}

impl IssuerSettings {
    /// Checks one `[[identity.issuers]]` table; `prefix` names it in errors.
    pub(crate) fn from_raw(
        prefix: &str,
        mut raw: RawIssuer,
        resource: &str,
        mode: InstallationTransport,
    ) -> Result<Self, Vec<ConfigurationError>> {
        let id = issuer_id(prefix, raw.id.clone());
        let user_type = user_type(raw.user_type);
        let algorithms = algorithms(prefix, raw.algorithms.clone());
        let max_scopes = max_scopes(prefix, &raw.max_scopes, user_type);
        let scopes = scope_source(prefix, &raw);
        let mut problems: Vec<ConfigurationError> = [
            id.as_ref().err(),
            algorithms.as_ref().err(),
            max_scopes.as_ref().err(),
            scopes.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        problems.append(&mut checks(prefix, &raw, mode));
        let introspection = declared_introspection(prefix, &mut raw, mode, &mut problems);
        let (Ok(id), Ok(algorithms), Ok(max_scopes), Ok(scopes), true) =
            (id, algorithms, max_scopes, scopes, problems.is_empty())
        else {
            return Err(problems);
        };
        let machine_marker = machine_marker(prefix, &raw).ok().flatten();
        let sender_constraint =
            sender_constraint(prefix, raw.sender_constraint).unwrap_or(SenderConstraint::None);
        Ok(Self {
            id,
            user_type,
            lane: Lane::new(raw.lane),
            algorithms,
            max_scopes,
            roles_claim: raw.roles_claim.as_deref().map(ClaimPath::new),
            machine_clients: clients(raw.machine_clients),
            agent_clients: clients(raw.agent_clients),
            allow_external_machines: raw.allow_external_machines,
            machine_marker,
            attributes: attributes(raw.attributes),
            audience: raw.expected_audience.unwrap_or_else(|| resource.to_owned()),
            issuer: raw.issuer,
            advertise: raw.advertise,
            clock_tolerance_seconds: raw.clock_tolerance_seconds,
            max_token_lifetime_seconds: raw.max_token_lifetime_seconds,
            require_at_jwt: raw.require_at_jwt,
            scopes,
            roles_allow: raw.roles_allow.map(|roles| roles.into_iter().collect()),
            roles_map: raw.roles_map,
            jwks_uri: raw.jwks_uri,
            sender_constraint,
            introspection,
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

    /// The lane of a request of this issuer (LIM-2.2): `external` for any request of an external
    /// issuer; else `agents` for a machine and for a client of `agent_clients`; else the one the
    /// issuer declares. `client` is the `client_id` of the token.
    pub(crate) fn lane_of(&self, user_type: UserType, client: Option<&str>) -> Lane {
        if self.user_type == UserType::External {
            return Lane::new(EXTERNAL.to_owned());
        }
        let assistant = client.is_some_and(|client| self.agent_clients.contains(client));
        if user_type == UserType::Machine || assistant {
            return Lane::new(AGENTS.to_owned());
        }
        self.lane.clone()
    }

    /// Whether some request of this issuer goes to `lane` (LIM-2.2, LIM-2.5a).
    #[must_use]
    pub fn uses_lane(&self, lane: &Lane) -> bool {
        let clients = self.machine_clients.iter().chain(&self.agent_clients);
        let mut of_clients = clients.map(|client| {
            let machine = self.machine_clients.contains(client);
            let user_type = if machine {
                UserType::Machine
            } else {
                self.user_type
            };
            self.lane_of(user_type, Some(client))
        });
        self.lane_of(self.user_type, None) == *lane || of_clients.any(|used| used == *lane)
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

    /// `introspection.client_secret`, when the issuer declares introspection (IDN-9.5):
    /// `secret:<name>`, or the absolute path of the file of the secret (ADM-10.5). The program
    /// reads it (OPS-4.1a).
    #[must_use]
    pub fn introspection_secret(&self) -> Option<&str> {
        self.introspection
            .as_ref()
            .map(|introspection| introspection.secret.as_str())
    }
}
