//! The keys of `[audit]` that the start-up reads: the retention of the audit log, its master
//! key, the seal signing key, the seal interval and delay, and group commit (ADM-2.9, RCP-2.8,
//! AUD-5.2a, AUD-6.3, AUD-6.6, AUD-7).

use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_audit::{
    CONFIRM_TIMEOUT_MS, GROUP_COMMIT_MS, GROUP_MAX_RECORDS, GroupCommit, SealSettings,
};
use accipiter_storage::secrets::SecretName;
use toml::{Table, Value};

use super::super::form::table_at;
use super::super::limits::count;
use super::super::merged::Found;
use super::super::problem::Problem;
use super::secret;

/// Every missing key of `[audit]` and every value outside its form (ADM-2.9, RCP-2.8, AUD-5.2a,
/// AUD-6.3, AUD-6.6).
pub(super) fn audit_findings(table: &Table, found: &mut Vec<Found>) {
    let audit = table_at(table, "audit");
    match audit.and_then(|audit| audit.get("retention_days")) {
        None => found.push((RETENTION_DAYS.to_owned(), Problem::Required)),
        Some(value) if retention_days(value).is_none() => {
            found.push((RETENTION_DAYS.to_owned(), Problem::ValueNotAllowed));
        }
        Some(_) => {}
    }
    if audit.and_then(|audit| audit.get("sealed_key")).is_none() {
        found.push((SEALED_KEY.to_owned(), Problem::Required));
    }
    group_commit_findings(table, found);
    seal_findings(table, found);
}

/// The dotted key of the secret of the seal signing key.
const SEAL_SIGNING_KEY: &str = "audit.seal_signing_key";

/// The keys of the seal interval and delay of `[audit]` (AUD-7.1, AUD-7.4).
const SEAL_SECONDS: [&str; 2] = ["seal_interval_seconds", "seal_max_delay_seconds"];

/// The seal signing key when it is missing or not a secret reference, and every key of the
/// seal interval and delay that is not an integer of at least 1 (ADM-2.9, AUD-7).
fn seal_findings(table: &Table, found: &mut Vec<Found>) {
    let audit = table_at(table, "audit");
    match audit.and_then(|audit| audit.get("seal_signing_key")) {
        None => found.push((SEAL_SIGNING_KEY.to_owned(), Problem::Required)),
        Some(value) if value.as_str().and_then(secret).is_none() => {
            found.push((SEAL_SIGNING_KEY.to_owned(), Problem::ValueNotAllowed));
        }
        Some(_) => {}
    }
    for key in SEAL_SECONDS {
        if let Some(value) = audit.and_then(|audit| audit.get(key))
            && count(value).is_none()
        {
            found.push((format!("audit.{key}"), Problem::ValueNotAllowed));
        }
    }
}

/// The seal interval and delay of `[audit]`, each with its default when absent.
pub(super) fn seal_settings(table: &Table) -> Option<SealSettings> {
    let audit = table_at(table, "audit");
    let defaults = SealSettings::default();
    let [interval, max_delay] = SEAL_SECONDS.map(|key| audit.and_then(|audit| audit.get(key)));
    let interval = interval.map_or(Some(defaults.interval_seconds()), count)?;
    let max_delay = max_delay.map_or(Some(defaults.max_delay_seconds()), count)?;
    Some(SealSettings::new(interval, max_delay))
}

/// The keys of group commit of `[audit]`, each with the values it accepts and its default
/// (AUD-6.3, AUD-6.6).
fn group_commit_keys() -> [(&'static str, RangeInclusive<u64>, u64); 3] {
    let defaults = GroupCommit::default();
    let millis = |duration: Duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    [
        ("group_commit_ms", GROUP_COMMIT_MS, millis(defaults.delay())),
        (
            "group_max_records",
            GROUP_MAX_RECORDS,
            u64::try_from(defaults.max_records().get()).unwrap_or(u64::MAX),
        ),
        (
            "confirm_timeout_ms",
            CONFIRM_TIMEOUT_MS,
            millis(defaults.confirm_timeout()),
        ),
    ]
}

/// The value of `value` when it is an integer within `range`.
fn within(value: &Value, range: &RangeInclusive<u64>) -> Option<u64> {
    value
        .as_integer()
        .and_then(|integer| u64::try_from(integer).ok())
        .filter(|integer| range.contains(integer))
}

/// Every key of group commit outside its range (ADM-2.9, AUD-6.3, AUD-6.6).
fn group_commit_findings(table: &Table, found: &mut Vec<Found>) {
    let audit = table_at(table, "audit");
    for (key, range, _) in group_commit_keys() {
        if let Some(value) = audit.and_then(|audit| audit.get(key))
            && within(value, &range).is_none()
        {
            found.push((format!("audit.{key}"), Problem::ValueNotAllowed));
        }
    }
}

/// The settings of group commit of `[audit]`, each key with its default when absent.
pub(super) fn group_commit(table: &Table) -> Option<GroupCommit> {
    let audit = table_at(table, "audit");
    let [delay, max_records, confirm_timeout] = group_commit_keys().map(|(key, range, default)| {
        audit
            .and_then(|audit| audit.get(key))
            .map_or(Some(default), |value| within(value, &range))
    });
    GroupCommit::new(delay?, max_records?, confirm_timeout?)
}

/// The dotted key of the retention of the audit log.
const RETENTION_DAYS: &str = "audit.retention_days";

/// The dotted key of the master key of the audit log (AUD-5.2a).
const SEALED_KEY: &str = "audit.sealed_key";

/// The days of `audit.retention_days`: an integer of at least 1 (ADM-2.9, decision 0077).
pub(super) fn retention_days(value: &Value) -> Option<NonZeroU32> {
    count(value)
        .and_then(|days| u32::try_from(days.get()).ok())
        .and_then(NonZeroU32::new)
}

/// The secret the key `key` of `[audit]` names.
pub(super) fn audit_secret(table: &Table, key: &str) -> Option<SecretName> {
    secret(table_at(table, "audit")?.get(key)?.as_str()?)
}
