//! The digest under which the durable place keeps the owner of a request, so that it never
//! holds the identity in clear (API-4.2, API-6.1).

use std::fmt::Write as _;

use accipiter_ports::{IssuerId, Subject};
use aws_lc_rs::digest::{SHA256, digest};

/// Whether `text` is a digest of [`owner_digest`]: 64 lower-case hexadecimal digits.
pub(crate) fn is_owner_digest(text: &str) -> bool {
    let digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    text.len() == 64 && text.bytes().all(digit)
}

/// The SHA-256 of the issuer identifier and the subject, each preceded by its length, so that
/// no two owners share a digest, in lower-case hexadecimal.
pub(crate) fn owner_digest(issuer_id: &IssuerId, subject: &Subject) -> String {
    let mut input = Vec::new();
    for part in [issuer_id.as_str(), subject.as_str()] {
        let length = u64::try_from(part.len()).unwrap_or(u64::MAX);
        input.extend_from_slice(&length.to_be_bytes());
        input.extend_from_slice(part.as_bytes());
    }
    digest(&SHA256, &input)
        .as_ref()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}
