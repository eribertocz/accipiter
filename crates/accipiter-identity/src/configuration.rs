//! The configuration of trusted issuers: the `[identity]` and `[[identity.issuers]]` keys
//! (IDN-2).
//!
//! [`RawIdentitySection`] is what the configuration file holds; [`IdentitySettings::from_raw`]
//! checks it and builds the typed issuers. An invalid configuration prevents start-up.

mod claim_path;
mod error;
mod issuer;
mod raw;

pub use claim_path::ClaimPath;
pub use error::{ConfigurationError, ConfigurationProblem};
pub use issuer::IssuerSettings;
pub use raw::{RawIdentitySection, RawIssuer, RawSenderConstraint, RawUserType};

use std::collections::BTreeSet;

/// The checked configuration of identity: the resource and the trusted issuers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentitySettings {
    resource: String,
    resource_name: Option<String>,
    issuers: Vec<IssuerSettings>,
}

impl IdentitySettings {
    /// Checks the `[identity]` section and builds the typed issuers.
    ///
    /// # Errors
    ///
    /// [`ConfigurationError`] naming the first invalid key, in the order of the file.
    pub fn from_raw(raw: RawIdentitySection) -> Result<Self, ConfigurationError> {
        if raw.resource.is_empty() {
            return Err(ConfigurationError::new(
                "identity.resource",
                ConfigurationProblem::Empty,
            ));
        }
        if raw.dev_issuer {
            return Err(ConfigurationError::new(
                "identity.dev_issuer",
                ConfigurationProblem::NotAvailableInThisVersion,
            ));
        }
        let mut addresses = BTreeSet::new();
        let mut identifiers = BTreeSet::new();
        let mut issuers = Vec::with_capacity(raw.issuers.len());
        for (index, raw_issuer) in raw.issuers.into_iter().enumerate() {
            let prefix = format!("identity.issuers[{index}]");
            let issuer = IssuerSettings::from_raw(&prefix, raw_issuer, &raw.resource)?;
            if !addresses.insert(issuer.issuer.clone()) {
                let problem = ConfigurationProblem::RepeatedIssuer;
                return Err(ConfigurationError::new(format!("{prefix}.issuer"), problem));
            }
            if !identifiers.insert(issuer.id.clone()) {
                let problem = ConfigurationProblem::RepeatedIdentifier;
                return Err(ConfigurationError::new(format!("{prefix}.id"), problem));
            }
            issuers.push(issuer);
        }
        Ok(Self {
            resource: raw.resource,
            resource_name: raw.resource_name,
            issuers,
        })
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
