//! The preference `wait` of the header `Prefer` (RFC 7240, section 4.3), with which a client asks
//! the status of a job to wait for its next state (JOB-2.5).

use std::time::Duration;

use accipiter_http::accept::list;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::response::Response;

/// The header with the preferences of a request.
const PREFER: HeaderName = HeaderName::from_static("prefer");

/// The header that says which were followed.
const PREFERENCE_APPLIED: HeaderName = HeaderName::from_static("preference-applied");

/// The time that `headers` ask to wait: the first preference `wait` that is a number of seconds.
/// Any other preference is ignored.
pub(crate) fn wait(headers: &HeaderMap) -> Option<Duration> {
    let preferences = list(headers, &PREFER)?;
    preferences.split(',').find_map(|preference| {
        let (name, value) = preference.split(';').next()?.split_once('=')?;
        let value = value.trim().trim_matches('"');
        let is_number = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
        (name.trim().eq_ignore_ascii_case("wait") && is_number)
            .then(|| Duration::from_secs(value.parse().unwrap_or(u64::MAX)))
    })
}

/// Says in `response` that its request waited for at most `waited`.
pub(crate) fn applied(response: &mut Response, waited: Duration) {
    let preference = format!("wait={}", waited.as_secs());
    if let Ok(value) = HeaderValue::from_str(&preference) {
        response.headers_mut().insert(PREFERENCE_APPLIED, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(values: &[&'static str]) -> Option<u64> {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(PREFER, HeaderValue::from_static(value));
        }
        wait(&headers).map(|wait| wait.as_secs())
    }

    #[test]
    fn job_2_5_the_wait_is_read_among_the_other_preferences() {
        assert_eq!(asked(&["wait=30"]), Some(30));
        assert_eq!(asked(&["respond-async, Wait = \"5\"; a=b"]), Some(5));
        assert_eq!(asked(&["respond-async", "wait=7, wait=9"]), Some(7));
        assert_eq!(asked(&["wait=99999999999999999999999"]), Some(u64::MAX));
    }

    #[test]
    fn job_2_5_a_preference_that_is_not_understood_is_ignored() {
        for values in [&[][..], &["wait"], &["wait=-1"], &["wait=soon"], &["wait="]] {
            assert_eq!(asked(values), None, "{values:?}");
        }
    }
}
