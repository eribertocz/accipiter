//! Size and format of the token: a JWS in compact serialization (IDN-3.1, IDN-3.2).

use accipiter_ports::IdentityRejection;
use serde_json::{Map, Value};

use crate::base64url;

/// The largest token, in bytes: 16 KiB (IDN-3.1).
pub(crate) const MAXIMUM_TOKEN_BYTES: usize = 16 * 1024;

/// A token split into its parts, not yet trusted.
pub(crate) struct ParsedToken<'a> {
    pub(crate) header: Map<String, Value>,
    pub(crate) algorithm: String,
    pub(crate) claims: Map<String, Value>,
    pub(crate) signing_input: &'a [u8],
    pub(crate) signature: Vec<u8>,
}

fn object(part: &str) -> Result<Map<String, Value>, IdentityRejection> {
    let bytes = base64url::decode(part).map_err(|_| IdentityRejection::TokenMalformed)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(members)) => Ok(members),
        _ => Err(IdentityRejection::TokenMalformed),
    }
}

/// Checks the size, then splits and decodes the three parts.
///
/// The header MUST name its algorithm and MUST NOT carry `crit`: Accipiter understands no
/// extension (RFC 7515, section 4.1.11). The `jwk`, `jku`, `x5u` and `x5c` headers are never read
/// (IDN-3.5).
pub(crate) fn parse(token: &str) -> Result<ParsedToken<'_>, IdentityRejection> {
    if token.len() > MAXIMUM_TOKEN_BYTES {
        return Err(IdentityRejection::TokenTooLarge);
    }
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(IdentityRejection::TokenMalformed);
    };
    let header_members = object(header)?;
    let claims = object(payload)?;
    let signature = base64url::decode(signature).map_err(|_| IdentityRejection::TokenMalformed)?;
    if header_members.contains_key("crit") {
        return Err(IdentityRejection::TokenMalformed);
    }
    let algorithm = header_members
        .get("alg")
        .and_then(Value::as_str)
        .ok_or(IdentityRejection::TokenMalformed)?
        .to_owned();
    let signing_length = header.len() + 1 + payload.len();
    Ok(ParsedToken {
        header: header_members,
        algorithm,
        claims,
        signing_input: token
            .as_bytes()
            .get(..signing_length)
            .ok_or(IdentityRejection::TokenMalformed)?,
        signature,
    })
}
