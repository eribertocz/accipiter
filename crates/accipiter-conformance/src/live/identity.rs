//! The identities of `conformance/fixtures/identities/` (CFS-2).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::failure::Failure;

/// An identity: who asks, and what its issuer states of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// The identifier of its issuer in the configuration.
    pub issuer: String,
    /// `sub`.
    pub subject: String,
    /// The scopes.
    pub scopes: Vec<String>,
    /// The roles.
    pub roles: Vec<String>,
    /// The attributes, each with its value.
    pub attributes: BTreeMap<String, String>,
    /// How its token differs from the one its issuer gives for the door that is asked.
    #[serde(default)]
    pub token: TokenForm,
}

/// What is not ordinary in the token of an identity of the attack catalog.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenForm {
    /// Its audience, in place of that of the door.
    pub audience: Option<String>,
    /// How long after the clock of the case it expires, in seconds; negative for one that has
    /// expired.
    pub expires_in_seconds: Option<i64>,
    /// Whether one byte of its signature is altered.
    #[serde(default)]
    pub has_altered_signature: bool,
}

/// The identity `name` of `fixtures`.
///
/// # Errors
///
/// [`Failure`] when its file cannot be read or holds something else.
pub fn identity(fixtures: &Path, name: &str) -> Result<Identity, Failure> {
    let failed =
        |error: &dyn std::fmt::Display| Failure::new(format!("read the identity `{name}`"), error);
    let file = fixtures.join("identities").join(format!("{name}.json"));
    let text = fs::read(file).map_err(|error| failed(&error))?;
    serde_json::from_slice(&text).map_err(|error| failed(&error))
}
