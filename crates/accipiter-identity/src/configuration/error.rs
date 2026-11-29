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
    /// A function this version does not provide yet.
    NotAvailableInThisVersion,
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
            Self::NotAvailableInThisVersion => "not yet available",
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
