//! The keys of `[doors.api]` that say what the door holds and keeps of its answers: the bytes
//! held before the first one leaves (API-3.5), how long the status of a request is kept (API-6.4),
//! and the limits of a batch (ADM-2.12).

use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_core::{BatchSettings, DEFAULT_STATUS_RETENTION};
use accipiter_door_api::DEFAULT_HELD_BYTES;
use toml::{Table, Value};

use super::form::{API, api_door};
use super::limits::byte_size;
use super::merged::Found;
use super::problem::Problem;

/// The range of `buffer_before_first_byte`: 64 KiB to 64 MiB (API-3.5).
const HELD_BYTES: RangeInclusive<u64> = 64 << 10..=64 << 20;

/// The range of `request_status_ttl_seconds` (API-6.4).
const STATUS_TTL: RangeInclusive<u64> = 60..=86_400;

/// The range of `batch_max_requests` (ADM-2.12).
const BATCH_REQUESTS: RangeInclusive<u64> = 1..=200;

/// The range of `batch_result_ttl_seconds` (ADM-2.12).
const BATCH_TTL: RangeInclusive<u64> = 60..=3_600;

/// What the door holds and keeps of its answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiAnswers {
    /// `buffer_before_first_byte`.
    pub held_bytes: usize,
    /// `request_status_ttl_seconds`.
    pub status_retention: Duration,
    /// `batch_max_requests` and `batch_result_ttl_seconds` (API-5.1, API-5.4).
    pub batches: BatchSettings,
}

/// The answers of `[doors.api]` of `table`, whether or not the door is turned on. A value out of
/// its range is `value not allowed`.
pub fn api_answers(table: &Table, found: &mut Vec<Found>) -> ApiAnswers {
    let mut within = |key: &str, range: &RangeInclusive<u64>, read: fn(&Value) -> Option<u64>| {
        let value = api_door(table).and_then(|api| api.get(key))?;
        let number = read(value).filter(|number| range.contains(number));
        if number.is_none() {
            found.push((format!("{API}.{key}"), Problem::ValueNotAllowed));
        }
        number
    };
    let held = within("buffer_before_first_byte", &HELD_BYTES, |value| {
        value.as_str().and_then(byte_size)
    });
    let retention = within("request_status_ttl_seconds", &STATUS_TTL, integer);
    let requests = within("batch_max_requests", &BATCH_REQUESTS, integer);
    let kept = within("batch_result_ttl_seconds", &BATCH_TTL, integer);
    let batches = BatchSettings::default();
    ApiAnswers {
        held_bytes: held
            .and_then(|held| usize::try_from(held).ok())
            .unwrap_or(DEFAULT_HELD_BYTES),
        status_retention: retention.map_or(DEFAULT_STATUS_RETENTION, Duration::from_secs),
        batches: BatchSettings {
            max_requests: requests
                .and_then(|requests| usize::try_from(requests).ok())
                .unwrap_or(batches.max_requests),
            result_ttl: kept.map_or(batches.result_ttl, Duration::from_secs),
        },
    }
}

/// An integer that is not negative.
fn integer(value: &Value) -> Option<u64> {
    value.as_integer().and_then(|it| u64::try_from(it).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (ApiAnswers, Vec<Found>) {
        let mut found = Vec::new();
        let answers = api_answers(&text.parse().unwrap(), &mut found);
        (answers, found)
    }

    #[test]
    fn api_3_5_and_api_6_4_the_keys_are_read_with_their_defaults() {
        let answers = |held_bytes, seconds| ApiAnswers {
            held_bytes,
            status_retention: Duration::from_secs(seconds),
            batches: BatchSettings::default(),
        };
        assert_eq!(read(""), (answers(8 << 20, 900), Vec::new()));
        let text = "[doors.api]\nenabled = false\nbuffer_before_first_byte = \"64KB\"\n\
                    request_status_ttl_seconds = 60\n";
        assert_eq!(read(text), (answers(64 << 10, 60), Vec::new()));
    }

    #[test]
    fn api_5_1_and_api_5_4_the_limits_of_a_batch_are_read_with_their_defaults() {
        let batches = |requests, seconds| BatchSettings {
            max_requests: requests,
            result_ttl: Duration::from_secs(seconds),
        };
        assert_eq!(read("").0.batches, batches(50, 300));
        let text = "[doors.api]\nbatch_max_requests = 7\nbatch_result_ttl_seconds = 90\n";
        assert_eq!(read(text).0.batches, batches(7, 90));
    }

    #[test]
    fn adm_2_12_each_key_that_0_11_0_reads_is_in_its_range() {
        for (key, allowed, refused) in [
            (
                "buffer_before_first_byte",
                ["\"64KB\"", "\"64MB\""],
                ["\"63KB\"", "\"65MB\""],
            ),
            (
                "request_status_ttl_seconds",
                ["60", "86400"],
                ["59", "86401"],
            ),
            ("batch_max_requests", ["1", "200"], ["0", "201"]),
            ("batch_result_ttl_seconds", ["60", "3600"], ["-1", "3601"]),
        ] {
            let with = |value| read(&format!("[doors.api]\n{key} = {value}\n")).1;
            for value in allowed {
                assert_eq!(with(value), Vec::new(), "{key} = {value}");
            }
            for value in refused {
                let expected = vec![(format!("{API}.{key}"), Problem::ValueNotAllowed)];
                assert_eq!(with(value), expected, "{key} = {value}");
            }
        }
    }
}
