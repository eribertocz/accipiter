//! `[sessions]` and `deployment.closed_sessions_poll_seconds`: the ticket-signing key, the
//! durations and the margin of a session, whether a client may choose its time zone, and how
//! often the list of closed sessions is read (SES-2.9, SES-3.3, SES-3.6, SES-3.7, OPS-3.3,
//! OPS-4.1a). `sessions.publication_poll_seconds` is read with `[mergus]`.
//!
//! From 0.4.0 `sessions.signing_key` is required (ADM-2.9). `max_duration_seconds` is at most
//! 86400 and `default_duration_seconds` at most `max_duration_seconds`; otherwise start-up fails
//! with `ACC_ADM_CONFIG_INVALID` and `value not allowed` (SES-3.6).

use std::time::Duration;

use accipiter_storage::secrets::SecretName;
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;

/// `sessions.default_duration_seconds` when it is absent: 8 hours **[Default]** (SES-3.6).
const DEFAULT_DURATION_SECONDS: u32 = 28_800;

/// `sessions.max_duration_seconds` when it is absent: 24 hours **[Default]** (SES-3.6).
const MAX_DURATION_SECONDS: u32 = 86_400;

/// The largest `sessions.max_duration_seconds` (SES-3.6).
const LARGEST_MAX_DURATION_SECONDS: u32 = 86_400;

/// `sessions.expiry_margin_seconds` when it is absent: 1 hour (SES-3.7).
const EXPIRY_MARGIN_SECONDS: u32 = 3_600;

/// `deployment.closed_sessions_poll_seconds` when it is absent: 5 seconds (OPS-3.3).
const CLOSED_SESSIONS_POLL_SECONDS: u64 = 5;

/// The key of the ticket-signing key.
const SIGNING_KEY: &str = "sessions.signing_key";

/// The `[sessions]` table every configuration of 0.4.0 declares (ADM-2.9), for tests.
#[cfg(test)]
pub const SESSION_KEYS: &str = "\n[sessions]\nsigning_key = \"secret:accipiter_session_key\"\n";

/// The settings of sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfiguration {
    /// `sessions.signing_key`: the secret of the ticket-signing key (SES-2.9, OPS-4.1a).
    pub signing_key: SecretName,
    /// `sessions.default_duration_seconds` (SES-3.6).
    pub default_duration_seconds: u32,
    /// `sessions.max_duration_seconds` (SES-3.6).
    pub max_duration_seconds: u32,
    /// `sessions.allow_client_time_zone` (SES-3.3), `false` when absent.
    pub allow_client_time_zone: bool,
    /// `sessions.expiry_margin_seconds` (SES-3.7).
    pub expiry_margin_seconds: u32,
    /// `deployment.closed_sessions_poll_seconds`, as a duration (OPS-3.3).
    pub closed_sessions_poll: Duration,
}

/// The settings of sessions of `table`, or `None` when the signing key is missing, which is
/// reported as `required`, or a value is not allowed, which is reported on its key.
pub fn sessions(table: &Table, found: &mut Vec<Found>) -> Option<SessionConfiguration> {
    let section = table_at(table, "sessions");
    let get = |key: &str| section.and_then(|section| section.get(key));
    let signing_key = signing_key(get("signing_key"), found);
    let max_duration = seconds(get("max_duration_seconds"), MAX_DURATION_SECONDS)
        .filter(|seconds| (1..=LARGEST_MAX_DURATION_SECONDS).contains(seconds));
    if max_duration.is_none() {
        found.push(not_allowed("sessions.max_duration_seconds"));
    }
    let default_duration = seconds(get("default_duration_seconds"), DEFAULT_DURATION_SECONDS)
        .filter(|seconds| *seconds >= 1 && max_duration.is_none_or(|max| *seconds <= max));
    if default_duration.is_none() {
        found.push(not_allowed("sessions.default_duration_seconds"));
    }
    let margin = seconds(get("expiry_margin_seconds"), EXPIRY_MARGIN_SECONDS);
    if margin.is_none() {
        found.push(not_allowed("sessions.expiry_margin_seconds"));
    }
    let poll = closed_sessions_poll(table, found);
    Some(SessionConfiguration {
        signing_key: signing_key?,
        default_duration_seconds: default_duration?,
        max_duration_seconds: max_duration?,
        allow_client_time_zone: get("allow_client_time_zone")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        expiry_margin_seconds: margin?,
        closed_sessions_poll: poll?,
    })
}

/// `sessions.signing_key`: a secret reference, required (ADM-2.9). A plain value is reported by
/// the form check.
fn signing_key(value: Option<&Value>, found: &mut Vec<Found>) -> Option<SecretName> {
    let Some(reference) = value.and_then(Value::as_str) else {
        found.push((SIGNING_KEY.to_owned(), Problem::Required));
        return None;
    };
    reference
        .strip_prefix(SECRET_PREFIX)
        .and_then(SecretName::new)
}

/// A whole number of seconds that fits 32 bits, `default` when absent; `None` otherwise.
fn seconds(value: Option<&Value>, default: u32) -> Option<u32> {
    match value {
        None => Some(default),
        Some(value) => u32::try_from(value.as_integer()?).ok(),
    }
}

/// `deployment.closed_sessions_poll_seconds`: at least one second, 5 when absent (OPS-3.3).
fn closed_sessions_poll(table: &Table, found: &mut Vec<Found>) -> Option<Duration> {
    let key = "closed_sessions_poll_seconds";
    let value = table_at(table, "deployment").and_then(|deployment| deployment.get(key));
    let seconds = match value {
        None => Some(CLOSED_SESSIONS_POLL_SECONDS),
        Some(value) => value
            .as_integer()
            .and_then(|seconds| u64::try_from(seconds).ok())
            .filter(|seconds| *seconds >= 1),
    };
    if seconds.is_none() {
        found.push(not_allowed(&format!("deployment.{key}")));
    }
    seconds.map(Duration::from_secs)
}

/// `value not allowed` on `key` (ADM-2.9).
fn not_allowed(key: &str) -> Found {
    (key.to_owned(), Problem::ValueNotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Option<SessionConfiguration>, Vec<Found>) {
        let mut found = Vec::new();
        let settings = sessions(&text.parse().unwrap(), &mut found);
        (settings, found)
    }

    #[test]
    fn ses_3_6_without_values_the_defaults_apply() {
        let (settings, found) = read(SESSION_KEYS);
        assert_eq!(found, Vec::new());
        assert_eq!(
            settings,
            Some(SessionConfiguration {
                signing_key: SecretName::new("accipiter_session_key").unwrap(),
                default_duration_seconds: 28_800,
                max_duration_seconds: 86_400,
                allow_client_time_zone: false,
                expiry_margin_seconds: 3_600,
                closed_sessions_poll: Duration::from_secs(5),
            })
        );
    }

    #[test]
    fn adm_2_9d_the_signing_key_is_required() {
        let (settings, found) = read("[sessions]\nallow_client_time_zone = true\n");
        assert_eq!(settings, None);
        assert_eq!(found, vec![(SIGNING_KEY.to_owned(), Problem::Required)]);
    }

    #[test]
    fn adm_2_9d_the_keys_of_0_4_0_are_required_and_bounded() {
        let (_, found) = read("[sessions]\nallow_client_time_zone = true\n");
        assert_eq!(found, vec![(SIGNING_KEY.to_owned(), Problem::Required)]);
        let cases = [
            (
                "max_duration_seconds = 86401\n",
                "sessions.max_duration_seconds",
            ),
            (
                "max_duration_seconds = 3600\ndefault_duration_seconds = 3601\n",
                "sessions.default_duration_seconds",
            ),
            (
                "[deployment]\nclosed_sessions_poll_seconds = 0\n",
                "deployment.closed_sessions_poll_seconds",
            ),
            (
                "[deployment]\nclosed_sessions_poll_seconds = -1\n",
                "deployment.closed_sessions_poll_seconds",
            ),
        ];
        for (keys, key) in cases {
            let (settings, found) = read(&format!("{SESSION_KEYS}{keys}"));
            assert_eq!(settings, None, "{keys}");
            assert_eq!(found, vec![not_allowed(key)], "{keys}");
        }
        let text = format!(
            "{SESSION_KEYS}max_duration_seconds = 86400\ndefault_duration_seconds = 86400\n\
             [deployment]\nclosed_sessions_poll_seconds = 1\n"
        );
        assert_eq!(read(&text).1, Vec::new());
    }

    #[test]
    fn ses_3_6_a_maximum_above_a_day_is_not_allowed() {
        let (settings, found) = read(&format!("{SESSION_KEYS}max_duration_seconds = 86401\n"));
        assert_eq!(settings, None);
        assert_eq!(found, vec![not_allowed("sessions.max_duration_seconds")]);
    }

    #[test]
    fn ses_3_6_a_default_above_the_maximum_is_not_allowed() {
        let text =
            format!("{SESSION_KEYS}max_duration_seconds = 3600\ndefault_duration_seconds = 3601\n");
        let (settings, found) = read(&text);
        assert_eq!(settings, None);
        assert_eq!(
            found,
            vec![not_allowed("sessions.default_duration_seconds")]
        );
        let text = format!(
            "{SESSION_KEYS}max_duration_seconds = 3600\ndefault_duration_seconds = 3600\n\
             allow_client_time_zone = true\nexpiry_margin_seconds = 60\n\
             [deployment]\nclosed_sessions_poll_seconds = 2\n"
        );
        let settings = read(&text).0.unwrap();
        assert_eq!(settings.default_duration_seconds, 3600);
        assert!(settings.allow_client_time_zone);
        assert_eq!(settings.expiry_margin_seconds, 60);
        assert_eq!(settings.closed_sessions_poll, Duration::from_secs(2));
    }

    #[test]
    fn ops_3_3_the_list_is_read_every_5_seconds_by_default_and_never_below_1() {
        let absent = read(SESSION_KEYS).0.unwrap();
        assert_eq!(absent.closed_sessions_poll, Duration::from_secs(5));
        let text = format!("{SESSION_KEYS}[deployment]\nclosed_sessions_poll_seconds = 1\n");
        assert_eq!(
            read(&text).0.unwrap().closed_sessions_poll,
            Duration::from_secs(1)
        );
        let text = format!("{SESSION_KEYS}[deployment]\nclosed_sessions_poll_seconds = 0\n");
        assert_eq!(
            read(&text).1,
            vec![not_allowed("deployment.closed_sessions_poll_seconds")]
        );
    }
}
