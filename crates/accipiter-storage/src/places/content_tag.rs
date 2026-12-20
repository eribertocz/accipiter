//! The version of an object in a local place: the SHA-256 of its content (OPS-2.3, OPS-2.10).
//!
//! A directory has no entity tag of its own. "Only if unchanged" compares the content, so the
//! version of a local object is its content, as a digest.

use std::fmt::Write as _;

use aws_lc_rs::digest::{SHA256, digest};

/// The SHA-256 of `bytes`, in lower-case hexadecimal.
pub(super) fn content_tag(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_2_10_the_tag_of_a_local_object_is_the_digest_of_its_content() {
        assert_eq!(
            content_tag(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_ne!(content_tag(b"queued"), content_tag(b"claimed"));
    }
}
