//! The checks of the claims and of the type, after the signature (IDN-3.7 to IDN-3.11).

use accipiter_ports::{IdentityRejection, Subject, UtcTimestamp};
use serde_json::{Map, Value};

use crate::configuration::IssuerSettings;

/// Nanoseconds in one second.
const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// The `typ` an access token carries (RFC 9068, section 2.1).
const ACCESS_TOKEN_TYPE: &str = "at+jwt";

/// `aud` MUST be, or contain, the expected audience (IDN-3.7).
pub(crate) fn check_audience(
    claims: &Map<String, Value>,
    expected: &str,
) -> Result<(), IdentityRejection> {
    let contained = match claims.get("aud") {
        Some(Value::String(audience)) => audience == expected,
        Some(Value::Array(audiences)) => audiences
            .iter()
            .any(|audience| audience.as_str() == Some(expected)),
        _ => false,
    };
    if contained {
        Ok(())
    } else {
        Err(IdentityRejection::AudienceMismatch)
    }
}

/// Reads a `NumericDate` claim as nanoseconds since the epoch.
///
/// `None` when absent; `Some(Err)` when it is not an integer number of seconds.
fn numeric_date(claims: &Map<String, Value>, name: &str) -> Option<Result<i128, ()>> {
    let value = claims.get(name)?;
    Some(
        value
            .as_i64()
            .map(|seconds| i128::from(seconds) * NANOSECONDS_PER_SECOND)
            .ok_or(()),
    )
}

/// `exp`, `nbf` and `iat` against `now` and the tolerance (IDN-3.8), then the maximum
/// lifetime (IDN-3.9). Returns `exp`.
///
/// A `NumericDate` that is not an integer number of seconds fails the check it belongs to.
pub(crate) fn check_validity(
    claims: &Map<String, Value>,
    issuer: &IssuerSettings,
    now: UtcTimestamp,
) -> Result<UtcTimestamp, IdentityRejection> {
    let now = now.unix_nanoseconds();
    let tolerance = i128::from(issuer.clock_tolerance_seconds) * NANOSECONDS_PER_SECOND;
    let expires = numeric_date(claims, "exp")
        .and_then(Result::ok)
        .ok_or(IdentityRejection::TokenExpired)?;
    if now >= expires + tolerance {
        return Err(IdentityRejection::TokenExpired);
    }
    let not_before = numeric_date(claims, "nbf").transpose();
    let issued_at = numeric_date(claims, "iat").transpose();
    let (Ok(not_before), Ok(issued_at)) = (not_before, issued_at) else {
        return Err(IdentityRejection::TokenNotYetValid);
    };
    if not_before.is_some_and(|not_before| now < not_before - tolerance)
        || issued_at.is_some_and(|issued_at| issued_at > now + tolerance)
    {
        return Err(IdentityRejection::TokenNotYetValid);
    }
    let maximum = i128::from(issuer.max_token_lifetime_seconds) * NANOSECONDS_PER_SECOND;
    if issued_at.is_some_and(|issued_at| expires - issued_at > maximum) {
        return Err(IdentityRejection::TokenLifetimeTooLong);
    }
    Ok(UtcTimestamp::from_unix_nanoseconds(expires))
}

/// `sub` is mandatory, a string of 1 to 200 characters (IDN-3.10).
pub(crate) fn check_subject(claims: &Map<String, Value>) -> Result<Subject, IdentityRejection> {
    let text = claims
        .get("sub")
        .and_then(Value::as_str)
        .ok_or(IdentityRejection::SubjectInvalid)?;
    Subject::new(text.to_owned()).map_err(|_| IdentityRejection::SubjectInvalid)
}

/// `typ` MUST be `at+jwt` when the issuer requires it (IDN-3.11).
pub(crate) fn check_type(
    header: &Map<String, Value>,
    issuer: &IssuerSettings,
) -> Result<(), IdentityRejection> {
    if issuer.require_at_jwt && header.get("typ").and_then(Value::as_str) != Some(ACCESS_TOKEN_TYPE)
    {
        return Err(IdentityRejection::TokenType);
    }
    Ok(())
}
