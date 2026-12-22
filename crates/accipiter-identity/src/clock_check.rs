//! The clock check of start-up: the clock of the replica against the `Date` header of each
//! issuer's discovery response (OPS-1.4, decision 0084).
//!
//! For each configured issuer, the discovery document is requested once, at the addresses of
//! IDN-2.4 in order, until one answers. A response without a valid `Date` header (an IMF-fixdate
//! of RFC 9110, section 5.6.7) is not compared, and no answer at all is not compared either. A
//! difference above that issuer's `clock_tolerance_seconds` (IDN-3.8) is reported; the program
//! raises the alarm. Nothing here stops the start-up.

use accipiter_contracts::calendar::{NANOSECONDS_PER_SECOND, SECONDS_PER_DAY, days_from_civil};
use accipiter_ports::{Clock, IssuerId};

use crate::configuration::IdentitySettings;
use crate::fetching::{FetchLimits, HttpsTransport};
use crate::keys::discovery::KeyLocation;

/// An issuer whose clock differs from that of the replica by more than its tolerance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockSkew {
    /// The internal identifier of the issuer.
    pub issuer_id: IssuerId,
    /// The difference, in whole seconds, rounded down.
    pub difference_seconds: u64,
}

/// The issuers of `settings` whose discovery response, fetched with `transport`, carries a
/// `Date` more than their clock tolerance away from `clock` at the time of the response.
pub fn clock_skews(
    settings: &IdentitySettings,
    transport: &dyn HttpsTransport,
    clock: &dyn Clock,
) -> Vec<ClockSkew> {
    settings
        .issuers()
        .iter()
        .filter_map(|issuer| {
            let KeyLocation::Discovery { documents } = KeyLocation::new(issuer.issuer(), None)
            else {
                return None;
            };
            let response = documents
                .iter()
                .find_map(|address| transport.get(address, FetchLimits::ISSUER).ok())?;
            let now = clock.now_utc();
            let date = imf_fixdate(response.date()?)?;
            let difference = (date - now.unix_nanoseconds()).unsigned_abs() / 1_000_000_000_u128;
            let tolerance = u128::from(issuer.clock_tolerance_seconds);
            (difference > tolerance).then(|| ClockSkew {
                issuer_id: issuer.id().clone(),
                difference_seconds: u64::try_from(difference).unwrap_or(u64::MAX),
            })
        })
        .collect()
}

/// The instant of an IMF-fixdate such as `Sun, 06 Nov 1994 08:49:37 GMT`, in nanoseconds since
/// the Unix epoch; `None` for any other text.
fn imf_fixdate(text: &str) -> Option<i128> {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = text.split(' ').collect();
    let [weekday, day, month, year, time, "GMT"] = parts.as_slice() else {
        return None;
    };
    let weekday = weekday.strip_suffix(',')?;
    if !DAYS.contains(&weekday) || day.len() != 2 || year.len() != 4 || time.len() != 8 {
        return None;
    }
    let month = i64::try_from(MONTHS.iter().position(|name| name == month)? + 1).ok()?;
    let day: i64 = digits(day)?;
    let year: i64 = digits(year)?;
    let clock: Vec<&str> = time.split(':').collect();
    let [hour, minute, second] = clock.as_slice() else {
        return None;
    };
    let (hour, minute, second): (i64, i64, i64) = (digits(hour)?, digits(minute)?, digits(second)?);
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(i128::from(year), i128::from(month), i128::from(day));
    let seconds = days * SECONDS_PER_DAY + i128::from(hour * 3600 + minute * 60 + second);
    Some(seconds * NANOSECONDS_PER_SECOND)
}

fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests;
