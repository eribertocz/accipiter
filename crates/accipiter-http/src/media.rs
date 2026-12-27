//! The kind of a request body, by its media type, and whether it is JSON in UTF-8 (API-2.8).

use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;

/// The media type of a JSON body.
const JSON: &str = "application/json";

/// The media type of a form body.
const FORM: &str = "application/x-www-form-urlencoded";

/// The kind of a request body, by its `Content-Type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// `application/json`, with no parameter other than `charset=utf-8`.
    Json,
    /// `application/x-www-form-urlencoded`.
    Form,
    /// No `Content-Type`.
    Untyped,
    /// Any other type, a JSON type with another parameter, or several `Content-Type` headers.
    Other,
}

/// The kind of the body of a request with `headers`.
pub fn body_kind(headers: &HeaderMap) -> BodyKind {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return if headers.contains_key(CONTENT_TYPE) {
            BodyKind::Other
        } else {
            BodyKind::Untyped
        };
    };
    let Ok(text) = value.to_str() else {
        return BodyKind::Other;
    };
    let mut parts = text.split(';').map(str::trim);
    let essence = parts.next().unwrap_or_default();
    if essence.eq_ignore_ascii_case(FORM) {
        BodyKind::Form
    } else if essence.eq_ignore_ascii_case(JSON) && parts.all(is_utf8_charset) {
        BodyKind::Json
    } else {
        BodyKind::Other
    }
}

/// Whether `parameter` is `charset=utf-8`, quoted or not, in any case.
fn is_utf8_charset(parameter: &str) -> bool {
    let Some((name, value)) = parameter.split_once('=') else {
        return false;
    };
    let value = value.trim().trim_matches('"');
    name.trim().eq_ignore_ascii_case("charset") && value.eq_ignore_ascii_case("utf-8")
}

/// Whether a request with `headers` and `body` meets API-2.8: without a body and without a
/// `Content-Type`, or with an `application/json` body in UTF-8.
#[must_use]
pub fn is_acceptable(headers: &HeaderMap, body: &[u8]) -> bool {
    match body_kind(headers) {
        BodyKind::Untyped => body.is_empty(),
        BodyKind::Json => std::str::from_utf8(body).is_ok(),
        BodyKind::Form | BodyKind::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use axum::http::header::CONTENT_TYPE;

    fn typed(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn api_2_8_json_in_utf_8_is_acceptable() {
        for value in [
            "application/json",
            "Application/JSON",
            "application/json; charset=utf-8",
            "application/json;charset=\"UTF-8\"",
        ] {
            assert!(is_acceptable(&typed(value), b"{}"), "{value}");
        }
        assert!(is_acceptable(&HeaderMap::new(), b""));
    }

    #[test]
    fn api_2_8_other_bodies_are_not_acceptable() {
        for value in [
            "text/plain",
            "application/json; charset=latin1",
            "application/json; version=2",
            "application/problem+json",
            "application/x-www-form-urlencoded",
        ] {
            assert!(!is_acceptable(&typed(value), b"{}"), "{value}");
        }
        assert!(!is_acceptable(&typed("application/json"), b"\xff"));
        assert!(!is_acceptable(&HeaderMap::new(), b"{}"));
        let mut twice = typed("application/json");
        twice.append(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        assert!(!is_acceptable(&twice, b"{}"));
    }
}
