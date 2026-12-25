//! The `[identity]` section as the configuration file holds it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

/// The `[identity]` section. An unknown key fails deserialization, naming the key.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawIdentitySection {
    /// `resource`: the canonical identifier of this Accipiter (IDN-11.2).
    pub resource: String,
    /// `resource_name`, for the protected resource metadata.
    #[serde(default)]
    pub resource_name: Option<String>,
    /// `dev_issuer` (IDN-12).
    #[serde(default)]
    pub dev_issuer: bool,
    /// `tls_trust_bundle`: a PEM file of the operator's certificate authorities, trusted in
    /// addition to those of the platform (IDN-2.4a). It is read at start, not here.
    #[serde(default)]
    pub tls_trust_bundle: Option<PathBuf>,
    /// `[[identity.issuers]]`.
    #[serde(default)]
    pub issuers: Vec<RawIssuer>,
}

/// `user_type` of an issuer (IDN-2.2).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RawUserType {
    /// `internal`.
    Internal,
    /// `external`.
    External,
    /// `machine`.
    Machine,
}

/// `sender_constraint` of an issuer (IDN-10).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RawSenderConstraint {
    /// `none`.
    #[default]
    None,
    /// `dpop`.
    Dpop,
    /// `mtls`.
    Mtls,
}

const fn default_clock_tolerance() -> u64 {
    60
}

const fn default_lifetime() -> u64 {
    3600
}

/// The claim of the scopes of a token (RFC 9068, IDN-6.2).
pub(crate) const SCOPE: &str = "scope";

fn default_scope_claim() -> String {
    SCOPE.to_owned()
}

/// One `[[identity.issuers]]` table. An unknown key fails deserialization, naming the key.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each one is an independent true or false key of the file"
)]
pub struct RawIssuer {
    /// `id`.
    pub id: String,
    /// `issuer`.
    pub issuer: String,
    /// `user_type`.
    pub user_type: RawUserType,
    /// `lane`.
    pub lane: String,
    /// `advertise`.
    pub advertise: bool,
    /// `algorithms`; without it, the default list of IDN-3.4.
    #[serde(default)]
    pub algorithms: Option<Vec<String>>,
    /// `max_scopes`.
    pub max_scopes: Vec<String>,
    /// `clock_tolerance_seconds`, 60 by default.
    #[serde(default = "default_clock_tolerance")]
    pub clock_tolerance_seconds: u64,
    /// `max_token_lifetime_seconds`, 3600 by default.
    #[serde(default = "default_lifetime")]
    pub max_token_lifetime_seconds: u64,
    /// `require_at_jwt`, `false` by default.
    #[serde(default)]
    pub require_at_jwt: bool,
    /// `scope_claim`, `scope` by default.
    #[serde(default = "default_scope_claim")]
    pub scope_claim: String,
    /// `scopes_in_both_claims`, `false` by default (IDN-6.2a).
    #[serde(default)]
    pub scopes_in_both_claims: bool,
    /// `roles_claim`.
    #[serde(default)]
    pub roles_claim: Option<String>,
    /// `roles_allow`.
    #[serde(default)]
    pub roles_allow: Option<Vec<String>>,
    /// `machine_clients`.
    #[serde(default)]
    pub machine_clients: Option<Vec<String>>,
    /// `agent_clients`: the assistants of a person, whose requests go to the lane `agents`
    /// (LIM-2.2a).
    #[serde(default)]
    pub agent_clients: Option<Vec<String>>,
    /// `machine_claim`: the claim path that marks a machine token, with `machine_claim_prefix`
    /// (IDN-8.3).
    #[serde(default)]
    pub machine_claim: Option<String>,
    /// `machine_claim_prefix`: how the value of `machine_claim` begins in a machine token.
    #[serde(default)]
    pub machine_claim_prefix: Option<String>,
    /// `sender_constraint`, `none` by default.
    #[serde(default)]
    pub sender_constraint: RawSenderConstraint,
    /// `[identity.issuers.roles_map]`.
    #[serde(default)]
    pub roles_map: BTreeMap<String, String>,
    /// `[identity.issuers.attributes]`: model attribute to claim path.
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    /// `[identity.issuers.introspection]`: check every token with the issuer (IDN-9). Without
    /// it, a revoked access ends only when the token expires (IDN-9.4).
    #[serde(default)]
    pub introspection: Option<RawIntrospection>,
    /// `jwks_uri` (IDN-2.4).
    #[serde(default)]
    pub jwks_uri: Option<String>,
    /// `expected_audience`.
    #[serde(default)]
    pub expected_audience: Option<String>,
    /// `allow_external_machines`, `false` by default.
    #[serde(default)]
    pub allow_external_machines: bool,
}

/// `[identity.issuers.introspection]`: the introspection endpoint of the issuer (RFC 7662,
/// IDN-9). An unknown key fails deserialization, naming the key.
///
/// With it, every token of the issuer that passes the checks of IDN-3 is also checked at the
/// endpoint, so a revoked token is refused at once. Without it, a revoked access ends only when
/// the token expires (IDN-9.4).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawIntrospection {
    /// `client_id`: the user of HTTP Basic (IDN-9.5).
    #[serde(default)]
    pub client_id: Option<String>,
    /// `endpoint`: the HTTPS address of the endpoint (IDN-9.5).
    #[serde(default)]
    pub endpoint: Option<String>,
    /// `client_secret`: the reference `secret:<name>` of the client secret (OPS-4.1a), or the
    /// absolute path of its file (ADM-10.5).
    #[serde(default)]
    pub client_secret: Option<String>,
    /// `cache_seconds`: how long an answer is kept in memory, 0 by default (IDN-9.2).
    #[serde(default)]
    pub cache_seconds: u64,
}
