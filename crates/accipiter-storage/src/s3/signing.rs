//! Signature Version 4 of Amazon S3, for a payload sent in a single chunk (TEC-4.3).
//!
//! It is a format around HMAC-SHA-256 and SHA-256 of `aws-lc-rs` (TEC-2.2, TEC-3.1): nothing
//! cryptographic is implemented here.

use std::fmt::Write as _;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};

use super::date::AmzDate;
use super::encoding::{encode_path, hex, uri_encode};

/// The SHA-256 of an empty payload, in lowercase hexadecimal.
pub const EMPTY_PAYLOAD_SHA256: &str =
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The algorithm of the `Authorization` header.
const ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// The service of every scope.
const SERVICE: &str = "s3";

/// The last element of every scope.
const TERMINATOR: &str = "aws4_request";

/// The credentials that sign a request.
#[derive(Clone, Copy)]
pub struct SigningCredentials<'a> {
    /// The access key id.
    pub access_key_id: &'a str,
    /// The secret access key.
    pub secret_access_key: &'a str,
}

impl std::fmt::Debug for SigningCredentials<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SigningCredentials")
            .finish_non_exhaustive()
    }
}

/// What the signature covers.
#[derive(Debug, Clone, Copy)]
pub struct SignedRequest<'a> {
    /// The method, in upper case.
    pub method: &'a str,
    /// The path, not encoded, starting with `/`. Each segment is URI-encoded once.
    pub path: &'a str,
    /// The query parameters, not encoded, in any order.
    pub query: &'a [(&'a str, &'a str)],
    /// The signed headers, with lowercase names, in any order. They include `host`.
    pub headers: &'a [(&'a str, &'a str)],
    /// The SHA-256 of the payload, in lowercase hexadecimal: the value of
    /// `x-amz-content-sha256`.
    pub payload_sha256: &'a str,
}

/// The SHA-256 of `payload`, in lowercase hexadecimal.
#[must_use]
pub fn payload_sha256(payload: &[u8]) -> String {
    hex(digest(&SHA256, payload).as_ref())
}

/// The canonical request of `request`.
#[must_use]
pub fn canonical_request(request: &SignedRequest<'_>) -> String {
    let mut query: Vec<(String, String)> = request
        .query
        .iter()
        .map(|(name, value)| (uri_encode(name), uri_encode(value)))
        .collect();
    query.sort();
    let query: Vec<String> = query
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let headers = sorted_headers(request.headers);
    let mut canonical_headers = String::new();
    for (name, value) in &headers {
        let _ = writeln!(canonical_headers, "{name}:{value}");
    }
    format!(
        "{}\n{}\n{}\n{canonical_headers}\n{}\n{}",
        request.method,
        encode_path(request.path),
        query.join("&"),
        signed_headers(&headers),
        request.payload_sha256
    )
}

/// The value of the `Authorization` header of `request`, signed with `credentials` at `date`
/// in `region`.
#[must_use]
pub fn authorization(
    request: &SignedRequest<'_>,
    credentials: &SigningCredentials<'_>,
    date: &AmzDate,
    region: &str,
) -> String {
    let scope = format!("{}/{region}/{SERVICE}/{TERMINATOR}", date.day());
    let string_to_sign = format!(
        "{ALGORITHM}\n{}\n{scope}\n{}",
        date.timestamp(),
        payload_sha256(canonical_request(request).as_bytes())
    );
    let secret = format!("AWS4{}", credentials.secret_access_key);
    let mut key = hmac(secret.as_bytes(), date.day().as_bytes());
    for part in [region, SERVICE, TERMINATOR] {
        key = hmac(&key, part.as_bytes());
    }
    let signature = hex(&hmac(&key, string_to_sign.as_bytes()));
    let headers = sorted_headers(request.headers);
    format!(
        "{ALGORITHM} Credential={}/{scope},SignedHeaders={},Signature={signature}",
        credentials.access_key_id,
        signed_headers(&headers)
    )
}

/// The headers sorted by name, each value trimmed with its inner runs of spaces collapsed.
fn sorted_headers(headers: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut sorted: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| {
            let value: Vec<&str> = value.split_whitespace().collect();
            (name.to_ascii_lowercase(), value.join(" "))
        })
        .collect();
    sorted.sort();
    sorted
}

fn signed_headers(headers: &[(String, String)]) -> String {
    let names: Vec<&str> = headers.iter().map(|(name, _)| name.as_str()).collect();
    names.join(";")
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    sign(&Key::new(HMAC_SHA256, key), data).as_ref().to_vec()
}
