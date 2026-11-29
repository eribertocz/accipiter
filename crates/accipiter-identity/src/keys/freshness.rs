//! How long fetched keys stay fresh and usable (IDN-4.1, IDN-4.2, IDN-4.3).

use std::time::Duration;

/// The shortest time keys are kept before a refresh (IDN-4.1).
pub(crate) const MINIMUM_FRESHNESS: Duration = Duration::from_mins(5);

/// The longest time keys are kept: past it without a successful refresh, every token of the
/// issuer is rejected (IDN-4.1, IDN-4.2).
pub(crate) const MAXIMUM_AGE: Duration = Duration::from_hours(24);

/// The shortest interval between two refresh attempts of one issuer: after a failed refresh
/// (IDN-4.2) and for an unknown `kid` (IDN-4.3).
pub(crate) const REFRESH_ATTEMPT_INTERVAL: Duration = Duration::from_secs(30);

/// The `max-age` of a `Cache-Control` value (RFC 9111, section 5.2.2.1), if it has a valid one.
///
/// `no-store` and `no-cache` mean no freshness at all. Directive names are compared without
/// regard to ASCII case.
fn max_age(cache_control: &str) -> Option<u64> {
    let mut found = None;
    for directive in cache_control.split(',').map(str::trim) {
        let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
        let name = name.trim();
        if name.eq_ignore_ascii_case("no-store") || name.eq_ignore_ascii_case("no-cache") {
            return Some(0);
        }
        if name.eq_ignore_ascii_case("max-age") && found.is_none() {
            let value = value.trim().trim_matches('"');
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            found = Some(value.parse().unwrap_or(u64::MAX));
        }
    }
    found
}

/// How long keys received with `cache_control` stay fresh: the `max-age`, within 5 minutes and
/// 24 hours (IDN-4.1). Without one, the keys have no freshness of their own and get the minimum.
pub(crate) fn freshness(cache_control: Option<&str>) -> Duration {
    let seconds = cache_control.and_then(max_age).unwrap_or(0);
    Duration::from_secs(seconds).clamp(MINIMUM_FRESHNESS, MAXIMUM_AGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(cache_control: Option<&str>) -> u64 {
        freshness(cache_control).as_secs()
    }

    #[test]
    fn idn_4_1_max_age_within_5_minutes_and_24_hours() {
        assert_eq!(seconds(Some("max-age=600")), 600);
        assert_eq!(seconds(Some("public, MAX-AGE = 3600 ")), 3600);
        assert_eq!(seconds(Some(r#"max-age="900""#)), 900);
        assert_eq!(seconds(Some("max-age=1")), 300);
        assert_eq!(seconds(Some("max-age=999999999999999999999999")), 86_400);
        assert_eq!(seconds(Some("max-age=86401")), 86_400);
    }

    #[test]
    fn idn_4_1_no_freshness_gives_the_minimum() {
        assert_eq!(seconds(None), 300);
        assert_eq!(seconds(Some("public")), 300);
        assert_eq!(seconds(Some("max-age=-5")), 300);
        assert_eq!(seconds(Some("max-age=")), 300);
        assert_eq!(seconds(Some("max-age=3600, no-cache")), 300);
        assert_eq!(seconds(Some("no-store")), 300);
    }
}
