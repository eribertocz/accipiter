//! The configuration of trusted issuers: the `[identity]` and `[[identity.issuers]]` keys
//! (IDN-2).
//!
//! [`RawIdentitySection`] is what the configuration file holds; [`IdentitySettings::from_raw`]
//! checks it and builds the typed issuers. An invalid configuration prevents start-up.

mod claim_path;
mod development_issuer;
mod error;
mod introspection;
mod issuer;
mod raw;

pub use claim_path::ClaimPath;
pub(crate) use development_issuer::{ID as DEVELOPMENT_ID, ISSUER as DEVELOPMENT_ISSUER};
pub use error::{ConfigurationError, ConfigurationProblem};
pub use issuer::IssuerSettings;
pub(crate) use issuer::{AttributeMapping, MachineMarker, ScopeSource, SenderConstraint};
pub(crate) use raw::SCOPE;
pub use raw::{RawIdentitySection, RawIntrospection, RawIssuer, RawSenderConstraint, RawUserType};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::installation_transport::InstallationTransport;

/// `environment`: where this Accipiter runs. A configuration without it runs in production
/// (ADM-2.9, PRI-3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Environment {
    /// `production`, and a configuration without `environment`.
    #[default]
    Production,
    /// `test`.
    Test,
    /// `development`.
    Development,
}

/// The checked configuration of identity: the resource, the trusted issuers and the file of the
/// operator's certificate authorities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentitySettings {
    resource: String,
    mcp_resource: Option<String>,
    resource_name: Option<String>,
    issuers: Vec<IssuerSettings>,
    mode: InstallationTransport,
    tls_trust_bundle: Option<PathBuf>,
}

/// Reports, at `prefix`, an issuer that repeats the `issuer` address or the `id` of an earlier
/// one; the test issuer of development mode comes first (IDN-2.7, IDN-12.8).
fn repeated(
    prefix: &str,
    raw: &RawIssuer,
    addresses: &mut BTreeSet<String>,
    identifiers: &mut BTreeSet<String>,
    problems: &mut Vec<ConfigurationError>,
) {
    if !addresses.insert(raw.issuer.clone()) {
        let problem = ConfigurationProblem::RepeatedIssuer;
        problems.push(ConfigurationError::new(format!("{prefix}.issuer"), problem));
    }
    if !identifiers.insert(raw.id.clone()) {
        let problem = ConfigurationProblem::RepeatedIdentifier;
        problems.push(ConfigurationError::new(format!("{prefix}.id"), problem));
    }
}

impl IdentitySettings {
    /// Checks the `[identity]` section in production, and builds the typed issuers.
    ///
    /// # Errors
    ///
    /// [`ConfigurationError`] naming the first invalid key, in the order of the file.
    pub fn from_raw(raw: RawIdentitySection) -> Result<Self, ConfigurationError> {
        Self::check(raw, Environment::Production).map_err(|mut problems| problems.remove(0))
    }

    /// Checks the `[identity]` section for `environment` without the door it is served behind, so
    /// never as plain HTTP on one computer: [`Self::check_with`] takes the transport.
    ///
    /// # Errors
    ///
    /// Every invalid key, in the order of the file; never an empty list.
    pub fn check(
        raw: RawIdentitySection,
        environment: Environment,
    ) -> Result<Self, Vec<ConfigurationError>> {
        let mode = InstallationTransport::read(&raw.resource, raw.dev_issuer, None);
        Self::check_with(raw, environment, mode)
    }

    /// Checks the `[identity]` section for `environment` in an installation whose transport is
    /// `mode`, and builds the typed issuers. In development mode the test issuer of IDN-12.8
    /// comes first among the issuers.
    ///
    /// # Errors
    ///
    /// Every invalid key, in the order of the file; never an empty list.
    pub fn check_with(
        raw: RawIdentitySection,
        environment: Environment,
        mode: InstallationTransport,
    ) -> Result<Self, Vec<ConfigurationError>> {
        let mut problems = Vec::new();
        let development = mode == InstallationTransport::Development;
        if development && environment == Environment::Production {
            let problem = ConfigurationProblem::DevelopmentIssuerInProduction;
            problems.push(ConfigurationError::new("identity.dev_issuer", problem));
        }
        let mut addresses = BTreeSet::new();
        let mut identifiers = BTreeSet::new();
        let mut issuers = Vec::with_capacity(raw.issuers.len() + 1);
        if development {
            addresses.insert(development_issuer::ISSUER.to_owned());
            identifiers.insert(development_issuer::ID.to_owned());
            issuers.extend(development_issuer::settings(&raw.resource));
        }
        for (index, raw_issuer) in raw.issuers.into_iter().enumerate() {
            let prefix = format!("identity.issuers[{index}]");
            let mut repeats = Vec::new();
            repeated(
                &prefix,
                &raw_issuer,
                &mut addresses,
                &mut identifiers,
                &mut repeats,
            );
            match IssuerSettings::from_raw(&prefix, raw_issuer, &raw.resource, mode) {
                Ok(issuer) => issuers.push(issuer),
                Err(mut found) => problems.append(&mut found),
            }
            problems.append(&mut repeats);
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        Ok(Self {
            resource: raw.resource,
            mcp_resource: None,
            resource_name: raw.resource_name,
            issuers,
            mode,
            tls_trust_bundle: raw.tls_trust_bundle,
        })
    }

    /// The same settings with the MCP door turned on, whose resource identifier is `resource`
    /// (`doors.mcp.resource`): the audience of the tokens at that door, except those of an issuer
    /// with `expected_audience` (MCP-2.4a, MCP-2.4b). Without it, no token is valid there.
    #[must_use]
    pub fn with_mcp_resource(mut self, resource: String) -> Self {
        for issuer in &mut self.issuers {
            issuer.admit_at_mcp(&resource);
        }
        self.mcp_resource = Some(resource);
        self
    }

    /// The resource identifier of the MCP door, when it is turned on (MCP-2.4a).
    #[must_use]
    pub fn mcp_resource(&self) -> Option<&str> {
        self.mcp_resource.as_deref()
    }

    /// `identity.tls_trust_bundle`: the file of the operator's certificate authorities, if
    /// declared (IDN-2.4a). It is read when the HTTPS client is built, at start.
    #[must_use]
    pub fn tls_trust_bundle(&self) -> Option<&Path> {
        self.tls_trust_bundle.as_deref()
    }

    /// The transport of the installation, which says the issuer addresses that may be requested
    /// (IDN-2.4, IDN-12.2).
    #[must_use]
    pub const fn installation_transport(&self) -> InstallationTransport {
        self.mode
    }

    /// The canonical identifier of this Accipiter (IDN-11.2).
    #[must_use]
    pub fn resource(&self) -> &str {
        &self.resource
    }

    /// The `resource_name` of the protected resource metadata, if declared (IDN-11.2).
    #[must_use]
    pub fn resource_name(&self) -> Option<&str> {
        self.resource_name.as_deref()
    }

    /// The trusted issuers, in the order of the file.
    #[must_use]
    pub fn issuers(&self) -> &[IssuerSettings] {
        &self.issuers
    }

    /// The issuer whose `issuer` address equals `address` exactly (IDN-2.3), if any.
    #[must_use]
    pub fn issuer_for(&self, address: &str) -> Option<&IssuerSettings> {
        self.issuers.iter().find(|issuer| issuer.issuer == address)
    }
}
