//! Browsers: the origins the door answers, preflights and their headers (API-2.6).

use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_EXPOSE_HEADERS, ACCESS_CONTROL_MAX_AGE, ACCESS_CONTROL_REQUEST_METHOD, ORIGIN,
};
use axum::http::{HeaderMap, HeaderValue, Method as HttpMethod, StatusCode};
use axum::response::Response;

use crate::settings::AllowedOrigins;

/// The headers a preflight allows (API-2.6).
const ALLOWED_HEADERS: &str = "Authorization, Content-Type, DPoP, Accipiter-Session, If-None-Match, \
                               Idempotency-Key, Prefer";

/// How long a browser may keep a preflight, in seconds (API-2.6).
const MAX_AGE: &str = "600";

/// The headers every response to an allowed origin exposes (API-2.6).
const EXPOSED_HEADERS: &str = "Accipiter-Request-Id, Content-Language, ETag, Accipiter-Total-Rows, \
                               Accipiter-Total-Pages, Location, Preference-Applied";

/// The web origin of a request, against `allowed_origins`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebOrigin {
    /// No `Origin` header: not a cross-origin request.
    Absent,
    /// An origin of `allowed_origins`.
    Allowed(HeaderValue),
    /// Any other origin, or several `Origin` headers.
    NotAllowed,
}

/// The web origin of a request with `headers`.
pub fn web_origin(headers: &HeaderMap, allowed: &AllowedOrigins) -> WebOrigin {
    let mut values = headers.get_all(ORIGIN).iter();
    match (values.next(), values.next()) {
        (None, _) => WebOrigin::Absent,
        (Some(value), None) if value.to_str().is_ok_and(|text| allowed.allows(text)) => {
            WebOrigin::Allowed(value.clone())
        }
        _ => WebOrigin::NotAllowed,
    }
}

/// Whether a request is a preflight: `OPTIONS` with `Origin` and
/// `Access-Control-Request-Method`.
pub fn is_preflight(method: &HttpMethod, headers: &HeaderMap) -> bool {
    method == HttpMethod::OPTIONS
        && headers.contains_key(ORIGIN)
        && headers.contains_key(ACCESS_CONTROL_REQUEST_METHOD)
}

/// The answer 204 to a preflight of an allowed origin, for a path answering `methods`, by
/// their HTTP names. Without any, it has no `Access-Control-Allow-Methods`.
#[must_use]
pub fn preflight(methods: &[&str]) -> Response {
    preflight_allowing(methods, HeaderValue::from_static(ALLOWED_HEADERS))
}

/// [`preflight`] for a door whose requests carry `headers` too, by their names (MCP-2.5).
#[must_use]
pub fn preflight_with(methods: &[&str], headers: &[&str]) -> Response {
    let named = format!("{ALLOWED_HEADERS}, {}", headers.join(", "));
    let allowed = HeaderValue::from_str(&named);
    let allowed = allowed.unwrap_or(HeaderValue::from_static(ALLOWED_HEADERS));
    preflight_allowing(methods, allowed)
}

/// The answer 204 to a preflight, which allows `methods` and the headers `allowed`.
fn preflight_allowing(methods: &[&str], allowed: HeaderValue) -> Response {
    let mut response = Response::default();
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    if !methods.is_empty()
        && let Ok(value) = HeaderValue::from_str(&methods.join(", "))
    {
        headers.insert(ACCESS_CONTROL_ALLOW_METHODS, value);
    }
    headers.insert(ACCESS_CONTROL_ALLOW_HEADERS, allowed);
    headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static(MAX_AGE));
    response
}

/// Adds the headers of an allowed origin to `response`; any other origin receives none.
/// `Access-Control-Allow-Credentials` is never sent (API-2.6, IDN-1.6).
pub fn decorate(response: &mut Response, origin: &WebOrigin) {
    let headers = response.headers_mut();
    if let WebOrigin::Allowed(value) = origin {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value.clone());
        headers.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(EXPOSED_HEADERS),
        );
    } else {
        headers.remove(ACCESS_CONTROL_ALLOW_METHODS);
        headers.remove(ACCESS_CONTROL_ALLOW_HEADERS);
        headers.remove(ACCESS_CONTROL_MAX_AGE);
    }
}
