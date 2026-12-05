//! The introspection of an issuer, checked (IDN-9.5).

use super::raw::RawIntrospection;
use super::{ConfigurationError, ConfigurationProblem};
use crate::fetching::DevelopmentMode;

/// The prefix of a secret reference (ADM-2.2).
const SECRET_PREFIX: &str = "secret:";

/// How an issuer is asked whether a token is still active (RFC 7662, IDN-9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IntrospectionSettings {
    /// `endpoint`: HTTPS, or HTTP in development mode.
    pub(crate) endpoint: String,
    /// `client_id`.
    pub(crate) client_id: String,
    /// The name of the secret of `client_secret`, without `secret:`.
    pub(crate) secret_name: String,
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
/// each of `client_id`, `endpoint` and `client_secret` is required, the endpoint uses HTTPS
/// outside development mode, and the secret is a reference (IDN-9.5, ADM-2.2).
pub(crate) fn introspection(
    prefix: &str,
    raw: RawIntrospection,
    mode: DevelopmentMode,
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
    let secret_name = secret.and_then(|reference| {
        let name = reference.strip_prefix(SECRET_PREFIX).map(str::to_owned);
        if name.is_none() {
            let key = format!("{prefix}.introspection.client_secret");
            let problem = ConfigurationProblem::SecretReferenceRequired;
            problems.push(ConfigurationError::new(key, problem));
        }
        name
    });
    match (client_id, endpoint, secret_name) {
        (Some(client_id), Some(endpoint), Some(secret_name)) if problems.is_empty() => {
            Ok(IntrospectionSettings {
                endpoint,
                client_id,
                secret_name,
                cache_seconds: raw.cache_seconds,
            })
        }
        _ => Err(problems),
    }
}
