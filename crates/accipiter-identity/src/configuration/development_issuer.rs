//! The settings of the test issuer of development mode (IDN-12.8).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{IssuerId, Lane, Scope, UserType};

use super::issuer::Audience;
use super::{AttributeMapping, ClaimPath, IssuerSettings, ScopeSource, SenderConstraint};
use crate::algorithm::Algorithm;

/// The `id` of the test issuer.
pub(crate) const ID: &str = "dev";

/// The `issuer` of the test issuer: the `iss` of its tokens.
pub(crate) const ISSUER: &str = "accipiter-dev";

/// The clock tolerance and the maximum lifetime of the test issuer: the defaults of IDN-3.8 and
/// IDN-3.9, as for any issuer that declares none.
const CLOCK_TOLERANCE_SECONDS: u64 = 60;
const MAXIMUM_LIFETIME_SECONDS: u64 = 3600;

/// The test issuer for the resource `resource`. `None` cannot happen: [`ID`] is a valid
/// identifier.
///
/// It is not listed in `authorization_servers` (`advertise = false`): `accipiter-dev` is not
/// the address of an authorization server a client could reach (RFC 9728, IDN-11.2).
pub(crate) fn settings(resource: &str) -> Option<IssuerSettings> {
    Some(IssuerSettings {
        id: IssuerId::new(ID.to_owned()).ok()?,
        issuer: ISSUER.to_owned(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        advertise: false,
        algorithms: BTreeSet::from([Algorithm::EdDsa]),
        max_scopes: Scope::ALL.into_iter().collect(),
        clock_tolerance_seconds: CLOCK_TOLERANCE_SECONDS,
        max_token_lifetime_seconds: MAXIMUM_LIFETIME_SECONDS,
        require_at_jwt: false,
        scopes: ScopeSource::Claim("scope".to_owned()),
        roles_claim: Some(ClaimPath::new("roles")),
        roles_allow: None,
        roles_map: BTreeMap::new(),
        attributes: AttributeMapping::Unregistered,
        machine_clients: BTreeSet::new(),
        agent_clients: BTreeSet::new(),
        allow_external_machines: false,
        machine_marker: None,
        jwks_uri: None,
        audience: Audience::new(None, resource),
        sender_constraint: SenderConstraint::None,
        introspection: None,
    })
}
