//! The introspection of an issuer, checked (IDN-9.5).

use std::path::Path;

use super::raw::RawIntrospection;
use super::{ConfigurationError, ConfigurationProblem};
use crate::installation_transport::InstallationTransport;

/// The prefix of a secret reference (ADM-2.2).
const SECRET_PREFIX: &str = "secret:";

/// How an issuer is asked whether a token is still active (RFC 7662, IDN-9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IntrospectionSettings {
    /// `endpoint`: an address the transport of the installation permits.
    pub(crate) endpoint: String,
    /// `client_id`.
    pub(crate) client_id: String,
    /// `client_secret`: `secret:<name>`, or the absolute path of the file of the secret
    /// (ADM-10.5).
    pub(crate) secret: String,
    /// `cache_seconds`; 0 keeps nothing (IDN-9.2).
    pub(crate) cache_seconds: u64,
}

/// The value of `key`, or `required` on `<prefix>.introspection.<key>`.
fn required(
    prefix: &str,
    key: &str,
    value: Option<String>,
    problems: &mut Vec<ConfigurationError>,
) -> Option<String> {
    if value.is_none() {
        let key = format!("{prefix}.introspection.{key}");
        problems.push(ConfigurationError::new(key, ConfigurationProblem::Required));
    }
    value
}

/// Checks `[identity.issuers.introspection]` of the issuer at `prefix`, in the order of its keys:
/// each of `client_id`, `endpoint` and `client_secret` is required, the endpoint is one the
/// transport of the installation permits, and the secret is a reference (IDN-9.5, ADM-2.2, ADM-10.5).
pub(crate) fn introspection(
    prefix: &str,
    raw: RawIntrospection,
    mode: InstallationTransport,
) -> Result<IntrospectionSettings, Vec<ConfigurationError>> {
    let mut problems = Vec::new();
    let client_id = required(prefix, "client_id", raw.client_id, &mut problems);
    let endpoint = required(prefix, "endpoint", raw.endpoint, &mut problems);
    if endpoint
        .as_deref()
        .is_some_and(|address| !mode.permits(address))
    {
        let key = format!("{prefix}.introspection.endpoint");
        let problem = ConfigurationProblem::IntrospectionHttpsRequired;
        problems.push(ConfigurationError::new(key, problem));
    }
    let secret = required(prefix, "client_secret", raw.client_secret, &mut problems);
    let secret = secret.filter(|reference| {
        let named = reference.starts_with(SECRET_PREFIX) || Path::new(reference).is_absolute();
        if !named {
            let key = format!("{prefix}.introspection.client_secret");
            let problem = ConfigurationProblem::SecretReferenceRequired;
            problems.push(ConfigurationError::new(key, problem));
        }
        named
    });
    match (client_id, endpoint, secret) {
        (Some(client_id), Some(endpoint), Some(secret)) if problems.is_empty() => {
            Ok(IntrospectionSettings {
                endpoint,
                client_id,
                secret,
                cache_seconds: raw.cache_seconds,
            })
        }
        _ => Err(problems),
    }
}
