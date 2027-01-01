//! The digest under which the durable place keeps the owner of a request, so that it never
//! holds the identity in clear (OPS-2.14, API-4.2, API-6.1).
//!
//! The input of a digest is the issuer identifier and the subject, each preceded by the 8-byte
//! big-endian count of its UTF-8 bytes. The digest is `k1:` followed by the HMAC-SHA-256 of the
//! input under the owner digest key, in lower-case hexadecimal. No other form is written or read
//! (OPS-2.14c).

use std::fmt;
use std::fmt::Write as _;

use accipiter_ports::{IssuerId, OwnerDigests, Subject};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::hmac;

/// The prefix of a digest (OPS-2.14).
const PREFIX: &str = "k1:";

/// The owner digest key, `storage.owner_digest_key`: 32 bytes used for nothing else
/// (OPS-2.14a, OPS-4.3). It never appears in `Debug`, and the durable place never holds it.
#[derive(Clone)]
pub struct OwnerDigestKey(hmac::Key);

impl OwnerDigestKey {
    /// The key of the 32 bytes `bytes`, the content of the secret (OPS-4.1a).
    #[must_use]
    pub fn new(bytes: &[u8; 32]) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, bytes))
    }

    /// The owner digest of the issuer `issuer_id` and the subject `subject` (OPS-2.14).
    #[must_use]
    pub fn digest(&self, issuer_id: &IssuerId, subject: &Subject) -> String {
        let tag = hmac::sign(&self.0, &input(issuer_id, subject));
        format!("{PREFIX}{}", hexadecimal(tag.as_ref()))
    }

    /// The digest of `parts` under the same key, for the use `label`, which no owner digest and no
    /// other use shares (REC-10.3b).
    pub(crate) fn labelled(&self, label: &str, parts: &[&str]) -> String {
        let input = [counted(&[label]), counted(parts)].concat();
        hexadecimal(hmac::sign(&self.0, &[&[0xff], input.as_slice()].concat()).as_ref())
    }

    /// Whether the stored digest `stored` is the digest of the owner `issuer_id` and
    /// `subject`; any other stored value matches no owner (OPS-2.14b).
    #[must_use]
    pub fn matches(&self, stored: &str, issuer_id: &IssuerId, subject: &Subject) -> bool {
        let expected = self.digest(issuer_id, subject);
        verify_slices_are_equal(stored.as_bytes(), expected.as_bytes()).is_ok()
    }
}

impl OwnerDigests for OwnerDigestKey {
    fn owner_digest(&self, issuer_id: &IssuerId, subject: &Subject) -> String {
        self.digest(issuer_id, subject)
    }
}

impl fmt::Debug for OwnerDigestKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwnerDigestKey")
            .finish_non_exhaustive()
    }
}

/// Whether `text` has the form of an owner digest (OPS-2.14c, ADM-10.9): `k1:` and 64 lower-case
/// hexadecimal digits.
pub(crate) fn is_owner_digest(text: &str) -> bool {
    let digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    text.strip_prefix(PREFIX)
        .is_some_and(|digits| digits.len() == 64 && digits.bytes().all(digit))
}

/// The input of a digest: each part as the 8-byte big-endian count of its UTF-8 bytes followed
/// by those bytes, so that no two owners share an input.
fn input(issuer_id: &IssuerId, subject: &Subject) -> Vec<u8> {
    counted(&[issuer_id.as_str(), subject.as_str()])
}

/// Each of `parts` after its count of bytes.
fn counted(parts: &[&str]) -> Vec<u8> {
    let mut input = Vec::new();
    for part in parts {
        let length = u64::try_from(part.len()).unwrap_or(u64::MAX);
        input.extend_from_slice(&length.to_be_bytes());
        input.extend_from_slice(part.as_bytes());
    }
    input
}

/// `bytes` in lower-case hexadecimal.
fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(issuer: &str, subject: &str) -> (IssuerId, Subject) {
        (
            IssuerId::new(issuer.to_owned()).unwrap(),
            Subject::new(subject.to_owned()).unwrap(),
        )
    }

    #[test]
    fn ops_2_14_a_digest_is_the_hmac_of_the_counted_parts_with_its_prefix() {
        let (issuer, subject) = owner("company", "analyst-1");
        let mut input = 7_u64.to_be_bytes().to_vec();
        input.extend_from_slice(b"company");
        input.extend_from_slice(&9_u64.to_be_bytes());
        input.extend_from_slice(b"analyst-1");
        let key = OwnerDigestKey::new(&[3; 32]);
        let expected = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &[3; 32]), &input);
        let found = key.digest(&issuer, &subject);
        assert_eq!(found, format!("k1:{}", hexadecimal(expected.as_ref())));
        assert_ne!(
            found,
            OwnerDigestKey::new(&[4; 32]).digest(&issuer, &subject)
        );
    }

    #[test]
    fn ops_2_14b_a_digest_matches_its_owner_and_nothing_else_matches() {
        let (issuer, subject) = owner("company", "analyst-1");
        let (other_issuer, other_subject) = owner("company", "analyst-2");
        let key = OwnerDigestKey::new(&[3; 32]);
        let stored = key.digest(&issuer, &subject);
        assert!(key.matches(&stored, &issuer, &subject));
        assert!(!key.matches(&stored, &other_issuer, &other_subject));
        let other_key = OwnerDigestKey::new(&[4; 32]).digest(&issuer, &subject);
        let without_prefix = stored.strip_prefix(PREFIX).unwrap();
        let upper = stored.to_uppercase();
        for stored in [&other_key, without_prefix, &upper, "", "k1:", "k2:00"] {
            assert!(!key.matches(stored, &issuer, &subject), "{stored}");
        }
    }

    #[test]
    fn ops_2_14c_only_the_prefix_and_64_digits_have_the_form_of_a_digest() {
        let (issuer, subject) = owner("company", "analyst-1");
        let digest = OwnerDigestKey::new(&[3; 32]).digest(&issuer, &subject);
        assert!(is_owner_digest(&digest));
        for other in [
            digest.strip_prefix(PREFIX).unwrap(),
            digest.get(..66).unwrap(),
            "k1:",
            "k2:00",
        ] {
            assert!(!is_owner_digest(other), "{other}");
        }
    }

    #[test]
    fn ops_2_14a_the_key_never_prints() {
        let key = OwnerDigestKey::new(&[0x41; 32]);
        assert_eq!(format!("{key:?}"), "OwnerDigestKey { .. }");
    }
}
