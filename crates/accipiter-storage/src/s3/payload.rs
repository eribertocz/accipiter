//! The digest of a payload, computed apart from the asynchronous threads when it is large.

use super::client::S3Error;
use super::signing::payload_sha256;

/// The payload from which the digest is computed on a thread of its own: below it, moving the
/// work costs more than the work.
const LARGE: usize = 1 << 20;

/// `payload` and its SHA-256 (Signature Version 4).
pub(super) async fn hashed(payload: Vec<u8>) -> Result<(Vec<u8>, String), S3Error> {
    if payload.len() < LARGE {
        let digest = payload_sha256(&payload);
        return Ok((payload, digest));
    }
    tokio::task::spawn_blocking(move || {
        let digest = payload_sha256(&payload);
        (payload, digest)
    })
    .await
    .map_err(|_| S3Error::Unavailable)
}
