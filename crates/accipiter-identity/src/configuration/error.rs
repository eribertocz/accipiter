//! Why the configuration of identity is invalid.

use std::fmt;

/// What is wrong with a key of the configuration. No variant carries the value of the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigurationProblem {
    /// The `id` has more than 32 characters (IDN-7.6).
    IdentifierTooLong,
    /// Two issuers have the same `id`.
    RepeatedIdentifier,
    /// Two issuers have the same `issuer` address (IDN-2.7).
    RepeatedIssuer,
    /// An external issuer declares `accipiter:audit`, `accipiter:operate` or `accipiter:admin`
    /// (IDN-2.6).
    PrivilegedScopeInExternalIssuer,
    /// A name that is not a scope of the service (IDN-6.1).
    UnknownScope,
    /// `none` or a symmetric algorithm (IDN-3.4).
    ForbiddenAlgorithm,
    /// A name that is not a supported algorithm (IDN-3.4).
    UnknownAlgorithm,
    /// The clock tolerance exceeds 300 seconds (IDN-3.8).
    ClockToleranceTooLarge,
    /// `machine_clients` in an external issuer without `allow_external_machines` (IDN-8.3).
    MachineClientsNotAllowed,
    /// `agent_clients` in an external issuer, whose requests have a lane of their own
    /// (LIM-2.2a).
    AgentClientsNotAllowed,
    /// A function this version does not provide yet.
    NotAvailableInThisVersion,
    /// An issuer address without HTTPS that the installation does not permit (IDN-2.4).
    HttpsRequired,
    /// `introspection.endpoint` without HTTPS that the installation does not permit (IDN-9.5).
    IntrospectionHttpsRequired,
    /// `introspection.client_secret` is neither `secret:<name>` (ADM-2.2) nor the absolute
    /// path of a file (ADM-10.5).
    SecretReferenceRequired,
    /// `identity.dev_issuer = true` with `environment = "production"` (IDN-12.3).
    DevelopmentIssuerInProduction,
    /// A key that must be declared with another one is missing: `machine_claim` and
    /// `machine_claim_prefix` go together (IDN-8.3, ADM-2.9), `scopes_in_both_claims` needs a
    /// `scope_claim` other than `scope` (IDN-6.2a), and `introspection` declares its
    /// `client_id`, `endpoint` and `client_secret` (IDN-9.5).
    Required,
}

impl ConfigurationProblem {
    /// The fixed message of the configuration report (ADM-2.11).
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::IdentifierTooLong => "identifier longer than 32 characters",
            Self::RepeatedIdentifier => "issuer identifier declared twice",
            Self::RepeatedIssuer => "issuer address declared twice",
            Self::PrivilegedScopeInExternalIssuer => "scope not allowed for an external issuer",
            Self::UnknownScope => "not a scope of the service",
            Self::ForbiddenAlgorithm | Self::UnknownAlgorithm => "algorithm not allowed",
            Self::ClockToleranceTooLarge => "clock tolerance above 300 seconds",
            Self::MachineClientsNotAllowed => "machine clients not allowed for an external issuer",
            Self::AgentClientsNotAllowed => "value not allowed",
            Self::NotAvailableInThisVersion => "not yet available",
            Self::HttpsRequired | Self::IntrospectionHttpsRequired => "HTTPS required",
            Self::SecretReferenceRequired => "secret reference required",
            Self::DevelopmentIssuerInProduction => "development issuer not allowed in production",
            Self::Required => "required",
        }
    }

    /// The identifier of the rule the problem breaks (ADM-2.11).
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::IdentifierTooLong => "IDN-7.6",
            Self::RepeatedIdentifier | Self::RepeatedIssuer => "IDN-2.7",
            Self::PrivilegedScopeInExternalIssuer => "IDN-2.6",
            Self::UnknownScope => "IDN-6.1",
            Self::ForbiddenAlgorithm | Self::UnknownAlgorithm => "IDN-3.4",
            Self::ClockToleranceTooLarge => "IDN-3.8",
            Self::MachineClientsNotAllowed => "IDN-8.3",
            Self::AgentClientsNotAllowed => "ADM-2.3",
            Self::NotAvailableInThisVersion => "ADM-2.12",
            Self::HttpsRequired => "IDN-2.4",
            Self::IntrospectionHttpsRequired => "IDN-9.5",
            Self::SecretReferenceRequired => "ADM-2.2",
            Self::DevelopmentIssuerInProduction => "IDN-12.3",
            Self::Required => "ADM-2.9",
        }
    }
}

/// An invalid key of the configuration: Accipiter does not start with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigurationError {
    key: String,
    problem: ConfigurationProblem,
}

impl ConfigurationError {
    pub(crate) fn new(key: impl Into<String>, problem: ConfigurationProblem) -> Self {
        Self {
            key: key.into(),
            problem,
        }
    }

    /// The code of the registry.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "ACC_ADM_CONFIG_INVALID"
    }

    /// The key at fault, such as `identity.issuers[1].max_scopes`.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// What is wrong with the key.
    #[must_use]
    pub const fn problem(&self) -> ConfigurationProblem {
        self.problem
    }
}

impl fmt::Display for ConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.key, self.problem.message())
    }
}

impl std::error::Error for ConfigurationError {}
