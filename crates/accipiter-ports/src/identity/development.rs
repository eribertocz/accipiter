//! The test issuer of development mode: the request for a token and the issuer interface
//! (IDN-12.7, IDN-12.8).

use std::fmt;

use serde_json::{Map, Value};

use super::{AccessToken, IssuerId};
use crate::{Randomness, UtcTimestamp};

/// The claims a token of the test issuer never takes from `attributes`, and that the test
/// issuer never maps to an attribute (IDN-12.8).
pub const REGISTERED_CLAIMS: [&str; 13] = [
    "iss",
    "sub",
    "aud",
    "exp",
    "iat",
    "nbf",
    "jti",
    "scope",
    "roles",
    "client_id",
    "azp",
    "act",
    "cnf",
];

/// The lifetime of a token when the request gives none, in seconds (IDN-12.7).
const DEFAULT_LIFETIME_SECONDS: u64 = 300;

/// The longest lifetime a request may ask for, in seconds (IDN-12.7).
const MAXIMUM_LIFETIME_SECONDS: u64 = 3600;

/// The longest subject, in characters (IDN-3.10).
const SUBJECT_MAXIMUM: usize = 200;

/// The body of `POST /dev/token` is not a valid request (`ACC_IDN_DEV_REQUEST_INVALID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevelopmentRequestInvalid;

impl DevelopmentRequestInvalid {
    /// The code of the registry.
    #[must_use]
    pub const fn code(self) -> &'static str {
        "ACC_IDN_DEV_REQUEST_INVALID"
    }
}

impl fmt::Display for DevelopmentRequestInvalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the request for a development token is invalid")
    }
}

impl std::error::Error for DevelopmentRequestInvalid {}

/// A valid request for a token of the test issuer (IDN-12.7).
#[derive(Clone, Debug, PartialEq)]
pub struct DevelopmentTokenRequest {
    /// `subject`: 1 to 200 characters.
    pub subject: String,
    /// `scopes`, in the order given; any string is accepted (the ceiling drops the rest).
    pub scopes: Vec<String>,
    /// `roles`, in the order given.
    pub roles: Vec<String>,
    /// `attributes`: each member becomes a top-level claim of the same name.
    pub attributes: Map<String, Value>,
    /// `lifetime_seconds`: 1 to 3600, 300 by default.
    pub lifetime_seconds: u64,
    /// `resource`: the identifier of the door the token is for, its `aud`; without it, that of
    /// the API door (MCP-2.4b). The issuer says which it knows
    /// ([`DevelopmentTokenIssuer::knows_resource`]).
    pub resource: Option<String>,
}

/// A list of strings, or nothing when the member is absent.
fn strings(value: Option<&Value>) -> Result<Vec<String>, DevelopmentRequestInvalid> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let items = value.as_array().ok_or(DevelopmentRequestInvalid)?;
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or(DevelopmentRequestInvalid)
        })
        .collect()
}

fn subject(value: Option<&Value>) -> Result<String, DevelopmentRequestInvalid> {
    let text = value
        .and_then(Value::as_str)
        .ok_or(DevelopmentRequestInvalid)?;
    let length = text.chars().count();
    if length == 0 || length > SUBJECT_MAXIMUM {
        return Err(DevelopmentRequestInvalid);
    }
    Ok(text.to_owned())
}

fn resource(value: Option<&Value>) -> Result<Option<String>, DevelopmentRequestInvalid> {
    value
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or(DevelopmentRequestInvalid)
        })
        .transpose()
}

fn attributes(value: Option<&Value>) -> Result<Map<String, Value>, DevelopmentRequestInvalid> {
    let Some(value) = value else {
        return Ok(Map::new());
    };
    let members = value.as_object().ok_or(DevelopmentRequestInvalid)?;
    if members
        .keys()
        .any(|name| REGISTERED_CLAIMS.contains(&name.as_str()))
    {
        return Err(DevelopmentRequestInvalid);
    }
    Ok(members.clone())
}

fn lifetime(value: Option<&Value>) -> Result<u64, DevelopmentRequestInvalid> {
    let Some(value) = value else {
        return Ok(DEFAULT_LIFETIME_SECONDS);
    };
    value
        .as_u64()
        .filter(|seconds| (1..=MAXIMUM_LIFETIME_SECONDS).contains(seconds))
        .ok_or(DevelopmentRequestInvalid)
}

impl DevelopmentTokenRequest {
    /// Reads the body of `POST /dev/token` (IDN-12.7).
    ///
    /// # Errors
    ///
    /// [`DevelopmentRequestInvalid`] for a body that is not a JSON object, an unknown member, a
    /// missing `subject`, or a member of another type or value than IDN-12.7 gives. An
    /// attribute named as a registered claim of [`REGISTERED_CLAIMS`] is invalid too: it would
    /// replace that claim.
    pub fn from_json(body: &[u8]) -> Result<Self, DevelopmentRequestInvalid> {
        let value: Value = serde_json::from_slice(body).map_err(|_| DevelopmentRequestInvalid)?;
        let members = value.as_object().ok_or(DevelopmentRequestInvalid)?;
        let known = [
            "subject",
            "scopes",
            "roles",
            "attributes",
            "lifetime_seconds",
            "resource",
        ];
        if members.keys().any(|name| !known.contains(&name.as_str())) {
            return Err(DevelopmentRequestInvalid);
        }
        Ok(Self {
            subject: subject(members.get("subject"))?,
            scopes: strings(members.get("scopes"))?,
            roles: strings(members.get("roles"))?,
            attributes: attributes(members.get("attributes"))?,
            lifetime_seconds: lifetime(members.get("lifetime_seconds"))?,
            resource: resource(members.get("resource"))?,
        })
    }
}

/// A token issued by the test issuer.
#[derive(Debug)]
pub struct DevelopmentToken {
    /// The token.
    pub access_token: AccessToken,
    /// Its lifetime, in seconds: `expires_in` of the answer.
    pub expires_in_seconds: u64,
}

/// The test issuer could not issue a token: its randomness or its encoding failed
/// (`ACC_INTERNAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevelopmentIssueFailed;

impl fmt::Display for DevelopmentIssueFailed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the test issuer could not issue a token")
    }
}

impl std::error::Error for DevelopmentIssueFailed {}

/// The test issuer of development mode (IDN-12.1).
pub trait DevelopmentTokenIssuer: Send + Sync {
    /// The internal identifier of the test issuer, `dev` (IDN-12.8).
    fn issuer_id(&self) -> &IssuerId;

    /// Whether `resource` is exactly the identifier of a door that is turned on, which a request
    /// may name (MCP-2.4b). By default none is: the request is then invalid.
    fn knows_resource(&self, _resource: &str) -> bool {
        false
    }

    /// Issues a token for `request` at the instant `now`, its `jti` drawn from `randomness`.
    ///
    /// # Errors
    ///
    /// [`DevelopmentIssueFailed`] when the randomness fails or the token cannot be encoded.
    fn issue(
        &self,
        request: &DevelopmentTokenRequest,
        now: UtcTimestamp,
        randomness: &dyn Randomness,
    ) -> Result<DevelopmentToken, DevelopmentIssueFailed>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Result<DevelopmentTokenRequest, DevelopmentRequestInvalid> {
        DevelopmentTokenRequest::from_json(body.as_bytes())
    }

    #[test]
    fn idn_12_7_a_valid_body_is_read_with_its_defaults() {
        let request = read(r#"{"subject":"alice"}"#).unwrap();
        assert_eq!(request.subject, "alice");
        assert!(request.scopes.is_empty() && request.roles.is_empty());
        assert_eq!(request.lifetime_seconds, 300);
        assert_eq!(request.resource, None);
        let request = read(
            r#"{"subject":"alice","scopes":["accipiter:query","other"],"roles":["r"],"attributes":{"zone":[1]},"lifetime_seconds":3600}"#,
        )
        .unwrap();
        assert_eq!(request.scopes, ["accipiter:query", "other"]);
        assert_eq!(request.attributes["zone"], serde_json::json!([1]));
        assert_eq!(request.lifetime_seconds, 3600);
    }

    #[test]
    fn mcp_2_4b_the_resource_is_an_optional_member() {
        let request = read(r#"{"subject":"a","resource":"https://m.test.example/mcp"}"#).unwrap();
        assert_eq!(
            request.resource.as_deref(),
            Some("https://m.test.example/mcp")
        );
    }

    #[test]
    fn idn_12_7_every_other_body_is_invalid() {
        let long = "a".repeat(201);
        let bodies = [
            String::new(),
            "[]".to_owned(),
            "{}".to_owned(),
            r#"{"subject":""}"#.to_owned(),
            format!(r#"{{"subject":"{long}"}}"#),
            r#"{"subject":1}"#.to_owned(),
            r#"{"subject":"a","other":1}"#.to_owned(),
            r#"{"subject":"a","scopes":"accipiter:query"}"#.to_owned(),
            r#"{"subject":"a","roles":[1]}"#.to_owned(),
            r#"{"subject":"a","attributes":[]}"#.to_owned(),
            r#"{"subject":"a","attributes":{"sub":"b"}}"#.to_owned(),
            r#"{"subject":"a","lifetime_seconds":3601}"#.to_owned(),
            r#"{"subject":"a","lifetime_seconds":0}"#.to_owned(),
            r#"{"subject":"a","lifetime_seconds":-1}"#.to_owned(),
            r#"{"subject":"a","lifetime_seconds":300.5}"#.to_owned(),
            r#"{"subject":"a","resource":1}"#.to_owned(),
            r#"{"subject":"a","resource":null}"#.to_owned(),
        ];
        for body in bodies {
            assert_eq!(read(&body), Err(DevelopmentRequestInvalid), "{body}");
        }
        assert_eq!(
            DevelopmentRequestInvalid.code(),
            "ACC_IDN_DEV_REQUEST_INVALID"
        );
    }
}
