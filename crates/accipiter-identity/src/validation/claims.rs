//! The checks of the claims and of the type, after the signature (IDN-3.7 to IDN-3.11).

use accipiter_ports::{IdentityRejection, Subject, UtcTimestamp};
use serde_json::{Map, Value};

use super::numeric_date::Exact;
use crate::configuration::IssuerSettings;

/// The forms of `typ` an access token carries (RFC 9068, section 4).
const ACCESS_TOKEN_TYPES: [&str; 2] = ["at+jwt", "application/at+jwt"];

/// A member that IDN-3 to IDN-8 read as a string: `None` when absent, malformed when present
/// with another JSON type (IDN-3.2).
pub(crate) fn text_member<'a>(
    members: &'a Map<String, Value>,
    name: &str,
) -> Result<Option<&'a str>, IdentityRejection> {
    match members.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(IdentityRejection::TokenMalformed),
    }
}

/// `aud` MUST be, or contain, the expected audience (IDN-3.7). An `aud` that is neither a string
/// nor a list of strings is malformed (IDN-3.2).
pub(crate) fn check_audience(
    claims: &Map<String, Value>,
    expected: &str,
) -> Result<(), IdentityRejection> {
    let contained = match claims.get("aud") {
        None => false,
        Some(Value::String(audience)) => audience == expected,
        Some(Value::Array(audiences)) => {
            let mut contained = false;
            for audience in audiences {
                let audience = audience.as_str().ok_or(IdentityRejection::TokenMalformed)?;
                contained |= audience == expected;
            }
            contained
        }
        Some(_) => return Err(IdentityRejection::TokenMalformed),
    };
    if contained {
        Ok(())
    } else {
        Err(IdentityRejection::AudienceMismatch)
    }
}

/// Reads a `NumericDate` claim: `None` when absent, malformed when it is not a JSON number
/// (IDN-3.2).
fn numeric_date(
    claims: &Map<String, Value>,
    name: &str,
) -> Result<Option<Exact>, IdentityRejection> {
    match claims.get(name) {
        None => Ok(None),
        Some(Value::Number(number)) => Exact::from_number(number)
            .map(Some)
            .ok_or(IdentityRejection::TokenMalformed),
        Some(_) => Err(IdentityRejection::TokenMalformed),
    }
}

/// `exp`, `nbf` and `iat` against `now` and the tolerance, at their exact value (IDN-3.8), then
/// the maximum lifetime (IDN-3.9). Returns `exp`, rounded down to the nanosecond.
pub(crate) fn check_validity(
    claims: &Map<String, Value>,
    issuer: &IssuerSettings,
    now: UtcTimestamp,
) -> Result<UtcTimestamp, IdentityRejection> {
    let expires = numeric_date(claims, "exp")?;
    let not_before = numeric_date(claims, "nbf")?;
    let issued_at = numeric_date(claims, "iat")?;
    let now = Exact::nanoseconds(now.unix_nanoseconds());
    let tolerance = Exact::seconds(issuer.clock_tolerance_seconds);
    let expires = expires.ok_or(IdentityRejection::TokenExpired)?;
    if expires <= now.minus(&tolerance) {
        return Err(IdentityRejection::TokenExpired);
    }
    let latest = now.plus(&tolerance);
    if not_before.is_some_and(|not_before| not_before > latest)
        || issued_at
            .as_ref()
            .is_some_and(|issued_at| *issued_at > latest)
    {
        return Err(IdentityRejection::TokenNotYetValid);
    }
    let maximum = Exact::seconds(issuer.max_token_lifetime_seconds);
    if issued_at.is_some_and(|issued_at| expires.minus(&issued_at) > maximum) {
        return Err(IdentityRejection::TokenLifetimeTooLong);
    }
    Ok(UtcTimestamp::from_unix_nanoseconds(
        expires.floor_nanoseconds(),
    ))
}

/// `sub` is mandatory, a string of 1 to 200 characters (IDN-3.10).
pub(crate) fn check_subject(claims: &Map<String, Value>) -> Result<Subject, IdentityRejection> {
    let text = text_member(claims, "sub")?.ok_or(IdentityRejection::SubjectInvalid)?;
    Subject::new(text.to_owned()).map_err(|_| IdentityRejection::SubjectInvalid)
}

/// `typ` MUST be `at+jwt` or `application/at+jwt`, without regard to ASCII case, when the issuer
/// requires it (IDN-3.11).
pub(crate) fn check_type(
    header: &Map<String, Value>,
    issuer: &IssuerSettings,
) -> Result<(), IdentityRejection> {
    if !issuer.require_at_jwt {
        return Ok(());
    }
    let typed = text_member(header, "typ")?.is_some_and(|typ| {
        ACCESS_TOKEN_TYPES
            .iter()
            .any(|expected| typ.eq_ignore_ascii_case(expected))
    });
    if !typed {
        return Err(IdentityRejection::TokenType);
    }
    Ok(())
}
