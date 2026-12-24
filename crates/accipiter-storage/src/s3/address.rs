//! The address of a request: the endpoint of the bucket, and the query as the signature encodes it.

use super::client::S3Error;
use super::encoding::uri_encode;

/// The scheme and the `host[:port]` of `endpoint`, which has no path other than `/`.
pub(super) fn split_endpoint(
    endpoint: &str,
    allow_http: bool,
) -> Result<(&'static str, &str), S3Error> {
    let (scheme, rest) = if let Some(rest) = endpoint.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = endpoint.strip_prefix("http://").filter(|_| allow_http) {
        ("http", rest)
    } else {
        return Err(S3Error::Unavailable);
    };
    let host = rest.strip_suffix('/').unwrap_or(rest);
    let valid = !host.is_empty()
        && !host.chars().any(|character| {
            matches!(character, '/' | '?' | '#' | '@') || character.is_whitespace()
        });
    if valid {
        Ok((scheme, host))
    } else {
        Err(S3Error::Unavailable)
    }
}

/// `?name=value&…`, encoded as the signature encodes it, or empty without parameters.
pub(super) fn query_string(query: &[(&str, &str)]) -> String {
    if query.is_empty() {
        return String::new();
    }
    let pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", uri_encode(name), uri_encode(value)))
        .collect();
    format!("?{}", pairs.join("&"))
}
