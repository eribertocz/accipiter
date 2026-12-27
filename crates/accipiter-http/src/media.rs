//! The kind of a request body, by its media type.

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
