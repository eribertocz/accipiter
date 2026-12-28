//! `[[limits.overrides]]`: the limits of a user or an issuer that replace those of the lane
//! (LIM-4.6). They are read and checked here.

use std::collections::BTreeSet;

use accipiter_identity::IdentitySettings;
use accipiter_limits::LimitOverride;
use accipiter_ports::{IssuerId, Lane};
use toml::{Table, Value};

use super::{DAILY_QUOTA, LANES, count, range_findings};
use crate::configuration::form::enumerated;
use crate::configuration::merged::Found;
use crate::configuration::problem::Problem;

/// The values an override may replace.
const VALUES: [&str; 3] = [
    "requests_per_minute",
    "concurrent_requests",
    "daily_quota_seconds",
];

/// The entries of `[[limits.overrides]]` of `limits`, each with its dotted path.
fn entries(limits: &Table) -> impl Iterator<Item = (String, &Table)> {
    let entries = limits.get("overrides").and_then(Value::as_array);
    let tables = entries.into_iter().flatten().filter_map(Value::as_table);
    tables
        .enumerate()
        .map(|(index, entry)| (format!("limits.overrides[{index}]"), entry))
}

/// Every value of an entry outside its enumeration or its range (ADM-2.9e).
pub(super) fn form_findings(limits: &Table, found: &mut Vec<Found>) {
    for (path, entry) in entries(limits) {
        enumerated(entry, "lane", &format!("{path}.lane"), &LANES, found);
        let [requests, concurrent, _] = VALUES;
        let ranges = [
            (requests, 1..=u64::MAX),
            (concurrent, 1..=u64::MAX),
            DAILY_QUOTA,
        ];
        range_findings(entry, &path, &ranges, found);
    }
}

/// The entries of a form that is valid. An issuer that `identity` does not declare, an entry
/// without a value, and one that repeats the issuer, the subject and the lane of an earlier one are
/// `value not allowed` (LIM-4.6). Without `identity`, whose problems are reported apart, no
/// issuer is compared.
pub(super) fn overrides(
    limits: &Table,
    identity: Option<&IdentitySettings>,
    found: &mut Vec<Found>,
) -> Vec<LimitOverride> {
    let mut overrides = Vec::new();
    let mut seen = BTreeSet::new();
    for (path, entry) in entries(limits) {
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        let (issuer, subject, lane) = (text("issuer"), text("subject"), text("lane"));
        if !VALUES.iter().any(|value| entry.contains_key(*value))
            || !seen.insert((issuer, subject, lane))
        {
            found.push((path.clone(), Problem::ValueNotAllowed));
        }
        let declared = |issuer: &str| {
            let issuers = identity.map(IdentitySettings::issuers);
            issuers.is_none_or(|issuers| issuers.iter().any(|known| known.id().as_str() == issuer))
        };
        let known = issuer.filter(|issuer| declared(issuer));
        let Some(issuer) = known.and_then(|issuer| IssuerId::new(issuer.to_owned()).ok()) else {
            found.push((format!("{path}.issuer"), Problem::ValueNotAllowed));
            continue;
        };
        let [requests, concurrent, quota] = VALUES.map(|key| entry.get(key).and_then(count));
        overrides.push(LimitOverride {
            issuer,
            subject: subject.map(str::to_owned),
            lane: lane.map(|lane| Lane::new(lane.to_owned())),
            requests_per_minute: requests,
            concurrent_requests: concurrent,
            daily_quota_seconds: quota,
        });
    }
    overrides
}

#[cfg(test)]
mod tests {
    use super::super::tests::{findings, read, valid};
    use super::*;

    #[test]
    fn lim_4_6_an_entry_names_an_issuer_and_perhaps_a_user_and_a_lane() {
        let settings = valid(
            "",
            "[[limits.overrides]]\nissuer = \"staff\"\nsubject = \"7c1f\"\nlane = \"agents\"\n\
             requests_per_minute = 300\n[[limits.overrides]]\nissuer = \"staff\"\n\
             daily_quota_seconds = 5\nconcurrent_requests = 2\n",
        );
        let [user, everyone] = settings.overrides.as_slice() else {
            panic!("two entries");
        };
        assert_eq!(user.subject.as_deref(), Some("7c1f"));
        assert_eq!(user.lane.as_ref().map(Lane::as_str), Some("agents"));
        assert_eq!(user.requests_per_minute, std::num::NonZeroU64::new(300));
        assert_eq!((&everyone.subject, &everyone.lane), (&None, &None));
        assert_eq!(everyone.concurrent_requests, std::num::NonZeroU64::new(2));
        assert_eq!(everyone.daily_quota_seconds, std::num::NonZeroU64::new(5));
    }

    // Covers: behavior/limits/basic.md#14
    #[test]
    fn lim_4_6_a_repeated_an_empty_and_an_undeclared_entry_are_not_allowed() {
        let entry = |lines: &str| format!("[[limits.overrides]]\n{lines}\n");
        let staff = "issuer = \"staff\"\nrequests_per_minute = 1";
        let not_allowed = |key: &str| vec![(key.to_owned(), Problem::ValueNotAllowed)];
        for (text, key) in [
            (entry(staff) + &entry(staff), "limits.overrides[1]"),
            (entry("issuer = \"staff\""), "limits.overrides[0]"),
            (
                entry("issuer = \"other\"\nrequests_per_minute = 1"),
                "limits.overrides[0].issuer",
            ),
            (
                entry("requests_per_minute = 1"),
                "limits.overrides[0].issuer",
            ),
        ] {
            assert_eq!(read("", &text).1, not_allowed(key), "{text}");
        }
        let subject = format!("{staff}\nsubject = \"a\"");
        assert_eq!(read("", &(entry(staff) + &entry(&subject))).1, vec![]);
    }

    #[test]
    fn adm_2_9e_the_values_of_an_entry_are_in_their_ranges() {
        for value in ["warm", "emergency"] {
            let expected = Problem::ValueNotIn(LANES.to_vec());
            let text = format!("[[limits.overrides]]\nlane = \"{value}\"\n");
            let expected = ("limits.overrides[0].lane".to_owned(), expected);
            assert_eq!(findings(&text), vec![expected], "{value}");
        }
        for (key, value) in [
            ("requests_per_minute", "0"),
            ("concurrent_requests", "-1"),
            ("daily_quota_seconds", "86400001"),
        ] {
            let expected = (
                format!("limits.overrides[0].{key}"),
                Problem::ValueNotAllowed,
            );
            let text = format!("[[limits.overrides]]\n{key} = {value}\n");
            assert_eq!(findings(&text), vec![expected], "{key} = {value}");
        }
    }
}
