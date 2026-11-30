//! The lines of a valid token: the identity, the dropped scopes and the security context
//! (IDN-5.1, IDN-6.3, IDN-7.6, IDN-13.4).

use accipiter_contracts::canonical::canonical_json;
use accipiter_core::{DroppedScope, Identity, SecurityEvent, UserType, ValidatedIdentity};
use serde_json::{Value, json};

/// How a dropped scope that is not a scope of the service is shown: its text is part of the
/// token (IDN-1.7, IDN-13.4).
const FOREIGN_SCOPE: &str = "<foreign>";

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// The three lines that follow the checks of a valid token.
pub fn identity_lines(validated: &ValidatedIdentity) -> String {
    let identity = &validated.identity;
    format!(
        "identity: {}\ndropped_scopes: {}\nsecurity_context: {}\n",
        canonical(&identity_document(identity)),
        canonical(&dropped_scopes(&validated.events)),
        canonical(&security_context(identity)),
    )
}

/// Canonical JSON (RFC 8785). A document of strings and lists cannot fail; `null` stands in for
/// what could.
fn canonical(value: &Value) -> String {
    canonical_json(value).unwrap_or_else(|_| "null".to_owned())
}

const fn user_type(user_type: UserType) -> &'static str {
    match user_type {
        UserType::Internal => "internal",
        UserType::External => "external",
        UserType::Machine => "machine",
    }
}

/// The fields of IDN-5.1: `expires_at` in RFC 3339 UTC, `actor` and `token_id` `null` when
/// absent, the scopes in the order of IDN-6.1.
fn identity_document(identity: &Identity) -> Value {
    let scopes: Vec<&str> = identity.scopes.iter().map(|scope| scope.name()).collect();
    json!({
        "issuer_id": identity.issuer_id.as_str(),
        "subject": identity.subject.as_str(),
        "user_type": user_type(identity.user_type),
        "lane": identity.lane.as_str(),
        "scopes": scopes,
        "roles": identity.roles,
        "attributes": identity.attributes,
        "actor": identity.actor,
        "token_id": identity.token_id,
        "expires_at": rfc3339(identity.expires_at.unix_nanoseconds()),
    })
}

/// The scopes dropped by the ceiling, in the order of the token (IDN-6.3).
fn dropped_scopes(events: &[SecurityEvent]) -> Value {
    let names: Vec<&str> = events
        .iter()
        .map(|event| match event {
            SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(scope)) => scope.name(),
            SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign) => FOREIGN_SCOPE,
        })
        .collect();
    json!(names)
}

/// What Menura would receive: `subject` as `<issuer_id>:<sub>` (IDN-7.6), roles and attributes.
fn security_context(identity: &Identity) -> Value {
    json!({
        "subject": identity.menura_subject(),
        "roles": identity.roles,
        "attributes": identity.attributes,
    })
}

/// The civil date of `days` since 1970-01-01, in the proleptic Gregorian calendar.
fn civil(days: i128) -> (i128, i128, i128) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month, day)
}

/// `unix_nanoseconds` as an RFC 3339 date-time in UTC, with the fraction of a second only when
/// it is not zero, without trailing zeros.
pub fn rfc3339(unix_nanoseconds: i128) -> String {
    let seconds = unix_nanoseconds.div_euclid(NANOSECONDS_PER_SECOND);
    let fraction = unix_nanoseconds.rem_euclid(NANOSECONDS_PER_SECOND);
    let (year, month, day) = civil(seconds.div_euclid(SECONDS_PER_DAY));
    let time = seconds.rem_euclid(SECONDS_PER_DAY);
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    let mut text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    if fraction != 0 {
        let digits = format!("{fraction:09}");
        text.push('.');
        text.push_str(digits.trim_end_matches('0'));
    }
    text.push('Z');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_13_4_expires_at_is_written_in_rfc_3339_utc() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(1_800_000_000 * NANOSECONDS_PER_SECOND),
            "2027-01-15T08:00:00Z"
        );
        assert_eq!(
            rfc3339(951_782_400 * NANOSECONDS_PER_SECOND + 500_000_000),
            "2000-02-29T00:00:00.5Z"
        );
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59.999999999Z");
    }
}
