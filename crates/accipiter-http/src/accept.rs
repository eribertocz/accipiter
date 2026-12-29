//! What a client says it takes: its media ranges in `Accept` (API-3.3) and its languages in
//! `Accept-Language` (DIS-10.2).
//!
//! The parameters of a media range, `q` included, are not read: API-3.3 matches ranges only.

use axum::http::header::{ACCEPT, ACCEPT_LANGUAGE};
use axum::http::{HeaderMap, HeaderName, HeaderValue};

/// Whether a request with `headers` accepts the media type `wanted`, one of the form
/// `type/subtype`. Without `Accept` it accepts any. With it, one of the media ranges of every
/// `Accept` header is `*/*`, the type followed by `/*`, or the media type, compared without
/// regard to case.
#[must_use]
pub fn accepts(headers: &HeaderMap, wanted: &str) -> bool {
    let mut values = headers.get_all(ACCEPT).iter().peekable();
    if values.peek().is_none() {
        return true;
    }
    let Some((wanted_type, _)) = wanted.split_once('/') else {
        return false;
    };
    values
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|range| range.split(';').next().unwrap_or_default().trim())
        .any(|range| {
            range == "*/*"
                || range.eq_ignore_ascii_case(wanted)
                || range
                    .strip_suffix("/*")
                    .is_some_and(|range_type| range_type.eq_ignore_ascii_case(wanted_type))
        })
}

/// The values of every `name` of `headers` as one list (RFC 9110, section 5.3); `None` without
/// the header, or when one is not text.
#[must_use]
pub fn list(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let values = headers.get_all(name).iter().map(HeaderValue::to_str);
    let values: Vec<&str> = values.collect::<Result<_, _>>().ok()?;
    (!values.is_empty()).then(|| values.join(", "))
}

/// The languages of the user (DIS-10.2).
#[must_use]
pub fn languages(headers: &HeaderMap) -> Option<String> {
    list(headers, &ACCEPT_LANGUAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARROW: &str = "application/vnd.apache.arrow.stream";
    const JSON: &str = "application/json";

    fn with(values: &[&'static str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(ACCEPT, HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn api_3_3_the_ranges_that_match_a_format() {
        for value in [
            "*/*",
            "application/*",
            "Application/Vnd.Apache.Arrow.Stream",
            "text/html, application/vnd.apache.arrow.stream;q=0.5",
        ] {
            assert!(accepts(&with(&[value]), ARROW), "{value}");
        }
        assert!(accepts(&HeaderMap::new(), JSON));
        assert!(accepts(&with(&["text/plain", "application/json"]), JSON));
    }

    #[test]
    fn api_3_3_the_ranges_that_do_not_match_a_format() {
        for value in ["application/json", "text/*", "application/problem+json", ""] {
            assert!(!accepts(&with(&[value]), ARROW), "{value}");
        }
        assert!(!accepts(&with(&[ARROW]), JSON));
    }
}
