//! SHA-256 over canonical JSON (RFC 8785), so that two replicas give the same bytes.

use accipiter_contracts::canonical::canonical_json;
use aws_lc_rs::digest::{SHA256, SHA256_OUTPUT_LEN, digest};
use serde_json::Value;

/// A SHA-256.
pub(crate) type Digest = [u8; SHA256_OUTPUT_LEN];

/// The SHA-256 of `bytes`.
pub(crate) fn of_bytes(bytes: &[u8]) -> Digest {
    let mut output = [0; SHA256_OUTPUT_LEN];
    output.copy_from_slice(digest(&SHA256, bytes).as_ref());
    output
}

/// The SHA-256 of the canonical JSON of `value`; `None` for a value that has none.
pub(crate) fn of_json(value: &Value) -> Option<Digest> {
    canonical_json(value)
        .ok()
        .map(|text| of_bytes(text.as_bytes()))
}

/// `digest` in lower-case hexadecimal.
pub(crate) fn hexadecimal(digest: &Digest) -> String {
    digest.iter().fold(String::new(), |mut text, byte| {
        for nibble in [byte >> 4, byte & 0xf] {
            text.extend(char::from_digit(u32::from(nibble), 16));
        }
        text
    })
}
