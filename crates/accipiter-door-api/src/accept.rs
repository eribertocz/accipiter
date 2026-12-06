//! The media type of each result format and the `Accept` check of API-3.3.
//!
//! A request without `Accept` accepts any format. With it, a format is accepted when one of the
//! media ranges of every `Accept` header is `*/*`, the type of the format followed by `/*`, or
//! the media type of the format, compared without regard to case. The parameters of a range,
//! `q` included, are not read: API-3.3 matches ranges only.

use accipiter_contracts::common::ResultFormat;
use axum::http::HeaderMap;
use axum::http::header::ACCEPT;

/// The media type of an Arrow IPC stream (API-3.3).
pub(crate) const ARROW_STREAM: &str = "application/vnd.apache.arrow.stream";

/// The media type of an `accipiter.result` document (API-3.3).
pub(crate) const JSON: &str = "application/json";

/// The media type of `format`.
pub(crate) const fn media_type(format: ResultFormat) -> &'static str {
    match format {
        ResultFormat::Arrow => ARROW_STREAM,
        ResultFormat::Json => JSON,
    }
}

/// Whether a request with `headers` accepts the media type of `format`.
pub(crate) fn accepts(headers: &HeaderMap, format: ResultFormat) -> bool {
    let mut values = headers.get_all(ACCEPT).iter().peekable();
    if values.peek().is_none() {
        return true;
    }
    let wanted = media_type(format);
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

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
            assert!(accepts(&with(&[value]), ResultFormat::Arrow), "{value}");
        }
        assert!(accepts(&HeaderMap::new(), ResultFormat::Json));
        assert!(accepts(
            &with(&["text/plain", "application/json"]),
            ResultFormat::Json
        ));
    }

    #[test]
    fn api_3_3_the_ranges_that_do_not_match_a_format() {
        for value in ["application/json", "text/*", "application/problem+json", ""] {
            assert!(!accepts(&with(&[value]), ResultFormat::Arrow), "{value}");
        }
        assert!(!accepts(
            &with(&["application/vnd.apache.arrow.stream"]),
            ResultFormat::Json
        ));
    }
}
