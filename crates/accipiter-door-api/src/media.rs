//! The media type of a request body: `application/json` in UTF-8 (API-2.8).

use accipiter_http::media::{BodyKind, body_kind};
use axum::http::HeaderMap;

/// Whether a request with `headers` and `body` meets API-2.8: without a body and without a
/// `Content-Type`, or with an `application/json` body in UTF-8.
pub(crate) fn is_acceptable(headers: &HeaderMap, body: &[u8]) -> bool {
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
