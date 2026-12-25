//! The limits that the administrator declares for a user or for an issuer (LIM-4.6).

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use accipiter_ports::{IssuerId, LimitedUser, UserLimits};

use crate::LimitOverride;

/// Whom an entry names: every user of an issuer, or one of them.
type Named = (IssuerId, Option<String>);

/// The declared limits, by whom they name.
pub struct Overrides(BTreeMap<Named, Vec<LimitOverride>>);

impl Overrides {
    /// The limits `declared` in the configuration.
    pub fn of(declared: &[LimitOverride]) -> Self {
        let mut named: BTreeMap<Named, Vec<LimitOverride>> = BTreeMap::new();
        for entry in declared {
            let name = (entry.issuer.clone(), entry.subject.clone());
            named.entry(name).or_default().push(entry.clone());
        }
        Self(named)
    }

    /// `lane`, the limits of the lane of `user`, with each value that is declared for the user in
    /// its place, higher or lower.
    pub fn apply(&self, user: &LimitedUser, lane: UserLimits) -> UserLimits {
        if self.0.is_empty() {
            return lane;
        }
        let entries = self.deciding(user);
        let value =
            |of: fn(&LimitOverride) -> Option<NonZeroU64>| entries.iter().copied().find_map(of);
        UserLimits {
            requests_per_minute: value(|entry| entry.requests_per_minute)
                .unwrap_or(lane.requests_per_minute),
            concurrent_requests: value(|entry| entry.concurrent_requests)
                .unwrap_or(lane.concurrent_requests),
            daily_quota_seconds: value(|entry| entry.daily_quota_seconds)
                .or(lane.daily_quota_seconds),
        }
    }

    /// The entries that hold for `user`, the one that decides first: those of the user before
    /// those of its issuer and, of each, the one that names the lane before the one that does not.
    fn deciding(&self, user: &LimitedUser) -> Vec<&LimitOverride> {
        let subject = Some(user.subject().as_str().to_owned());
        let of = |subject| {
            let named = self.0.get(&(user.issuer_id().clone(), subject));
            named.map_or(&[][..], Vec::as_slice)
        };
        let mut deciding = Vec::new();
        for entries in [of(subject), of(None)] {
            let named = |entry: &&LimitOverride| entry.lane.as_ref() == Some(user.lane());
            deciding.extend(entries.iter().filter(named));
            deciding.extend(entries.iter().filter(|entry| entry.lane.is_none()));
        }
        deciding
    }
}

#[cfg(test)]
mod tests {
    use accipiter_ports::{Lane, Subject};

    use super::*;
    use crate::testing::count;

    const LANE: UserLimits = UserLimits {
        requests_per_minute: NonZeroU64::MIN.saturating_add(119),
        concurrent_requests: NonZeroU64::MIN.saturating_add(7),
        daily_quota_seconds: None,
    };

    fn entry(subject: Option<&str>, lane: Option<&str>, rate: u64) -> LimitOverride {
        LimitOverride {
            issuer: IssuerId::new("partners".to_owned()).unwrap(),
            subject: subject.map(str::to_owned),
            lane: lane.map(|lane| Lane::new(lane.to_owned())),
            requests_per_minute: NonZeroU64::new(rate),
            concurrent_requests: None,
            daily_quota_seconds: None,
        }
    }

    fn user(issuer: &str, subject: &str, lane: &str) -> LimitedUser {
        LimitedUser::new(
            IssuerId::new(issuer.to_owned()).unwrap(),
            Subject::new(subject.to_owned()).unwrap(),
            Lane::new(lane.to_owned()),
        )
    }

    // Covers: behavior/limits/basic.md#13
    #[test]
    fn lim_4_6_an_issuer_one_of_its_users_and_another_issuer_have_each_their_limit() {
        let declared = Overrides::of(&[entry(None, None, 30), entry(Some("ana"), None, 600)]);
        let rate = |issuer, subject| {
            let limits = declared.apply(&user(issuer, subject, "screen"), LANE);
            limits.requests_per_minute.get()
        };
        assert_eq!(rate("partners", "ana"), 600, "higher than the lane");
        assert_eq!(rate("partners", "luis"), 30, "lower than the lane");
        assert_eq!(rate("company", "ana"), 120, "another issuer: the lane's");
    }

    #[test]
    fn lim_4_6_the_entry_that_names_the_lane_decides_between_two_of_the_same_kind() {
        let declared = Overrides::of(&[
            entry(None, Some("agents"), 1),
            entry(Some("ana"), None, 2),
            entry(Some("ana"), Some("reports"), 3),
            entry(None, None, 4),
        ]);
        let rate = |subject, lane| {
            let limits = declared.apply(&user("partners", subject, lane), LANE);
            limits.requests_per_minute.get()
        };
        assert_eq!(rate("ana", "reports"), 3);
        assert_eq!(rate("ana", "agents"), 2, "the user before the issuer");
        assert_eq!(rate("luis", "agents"), 1);
        assert_eq!(rate("luis", "reports"), 4);
    }

    #[test]
    fn lim_4_6_each_value_is_decided_apart() {
        let quota = LimitOverride {
            requests_per_minute: None,
            daily_quota_seconds: Some(count(60)),
            ..entry(Some("ana"), Some("screen"), 1)
        };
        let declared = Overrides::of(&[quota, entry(None, None, 30)]);
        let limits = declared.apply(&user("partners", "ana", "screen"), LANE);
        let expected = UserLimits {
            requests_per_minute: count(30),
            daily_quota_seconds: Some(count(60)),
            ..LANE
        };
        assert_eq!(limits, expected);
    }
}
