//! The digest under which the durable place keeps the owner of a request, so that it never
//! holds the identity in clear (OPS-2.14, API-4.2, API-6.1).
//!
//! The input of a digest is the issuer identifier and the subject, each preceded by the 8-byte
//! big-endian count of its UTF-8 bytes. Two forms exist: the **keyed form**, `k1:` followed by
//! the HMAC-SHA-256 of the input under the owner digest key, and the **unkeyed form**, the
//! SHA-256 of the input with no prefix, both in lower-case hexadecimal. From
//! 0.7.0 only the keyed form is written (OPS-2.14c), and both are read (OPS-2.14b).

use std::fmt;
use std::fmt::Write as _;

use accipiter_ports::{IssuerId, OwnerDigests, Subject};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hmac;

/// The prefix of a digest in the keyed form (OPS-2.14).
const KEYED_PREFIX: &str = "k1:";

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

    /// The owner digest of the issuer `issuer_id` and the subject `subject` in the keyed form
    /// (OPS-2.14), the one this version writes (OPS-2.14c).
    #[must_use]
    pub fn keyed(&self, issuer_id: &IssuerId, subject: &Subject) -> String {
        let tag = hmac::sign(&self.0, &input(issuer_id, subject));
        format!("{KEYED_PREFIX}{}", hexadecimal(tag.as_ref()))
    }

    /// Whether the stored digest `stored` is the digest of the owner `issuer_id` and
    /// `subject`, in the keyed or in the unkeyed form; any other stored value matches no owner
    /// (OPS-2.14b).
    #[must_use]
    pub fn matches(&self, stored: &str, issuer_id: &IssuerId, subject: &Subject) -> bool {
        let expected = match stored.strip_prefix(KEYED_PREFIX) {
            Some(_) => self.keyed(issuer_id, subject),
            None => unkeyed(issuer_id, subject),
        };
        verify_slices_are_equal(stored.as_bytes(), expected.as_bytes()).is_ok()
    }
}

impl OwnerDigests for OwnerDigestKey {
    fn owner_digest(&self, issuer_id: &IssuerId, subject: &Subject) -> String {
        self.keyed(issuer_id, subject)
    }
}

impl fmt::Debug for OwnerDigestKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwnerDigestKey")
            .finish_non_exhaustive()
    }
}

/// The owner digest of the issuer `issuer_id` and the subject `subject` in the unkeyed form,
/// the one written before 0.7.0 (OPS-2.14, OPS-2.14b): 64 lower-case hexadecimal characters.
pub(crate) fn unkeyed(issuer_id: &IssuerId, subject: &Subject) -> String {
    hexadecimal(digest(&SHA256, &input(issuer_id, subject)).as_ref())
}

/// Whether `text` is an owner digest in one of the forms this version reads (OPS-2.14b, ADM-10.9):
/// the unkeyed form, 64 lower-case hexadecimal digits, or the keyed form, `k1:` and 64 of them.
pub(crate) fn is_owner_digest(text: &str) -> bool {
    let digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    let digits = text.strip_prefix(KEYED_PREFIX).unwrap_or(text);
    digits.len() == 64 && digits.bytes().all(digit)
}

/// The input of a digest: each part as the 8-byte big-endian count of its UTF-8 bytes followed
/// by those bytes, so that no two owners share an input.
fn input(issuer_id: &IssuerId, subject: &Subject) -> Vec<u8> {
    let mut input = Vec::new();
    for part in [issuer_id.as_str(), subject.as_str()] {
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
    fn ops_2_14_the_unkeyed_form_is_the_sha_256_of_the_counted_parts() {
        let (issuer, subject) = owner("company", "analyst-1");
        let mut input = 7_u64.to_be_bytes().to_vec();
        input.extend_from_slice(b"company");
        input.extend_from_slice(&9_u64.to_be_bytes());
        input.extend_from_slice(b"analyst-1");
        let found = unkeyed(&issuer, &subject);
        assert_eq!(found, hexadecimal(digest(&SHA256, &input).as_ref()));
        assert_eq!(found.len(), 64);
        assert!(found.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
    }

    #[test]
    fn ops_2_14_the_keyed_form_is_the_hmac_of_the_input_with_its_prefix() {
        let (issuer, subject) = owner("company", "analyst-1");
        let key = OwnerDigestKey::new(&[3; 32]);
        let expected = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &[3; 32]),
            &input(&issuer, &subject),
        );
        let found = key.keyed(&issuer, &subject);
        assert_eq!(found, format!("k1:{}", hexadecimal(expected.as_ref())));
        assert_ne!(
            found,
            OwnerDigestKey::new(&[4; 32]).keyed(&issuer, &subject)
        );
    }

    #[test]
    fn ops_2_14b_both_forms_match_their_owner_and_nothing_else_matches() {
        let (issuer, subject) = owner("company", "analyst-1");
        let (other_issuer, other_subject) = owner("company", "analyst-2");
        let key = OwnerDigestKey::new(&[3; 32]);
        for stored in [key.keyed(&issuer, &subject), unkeyed(&issuer, &subject)] {
            assert!(key.matches(&stored, &issuer, &subject), "{stored}");
            assert!(!key.matches(&stored, &other_issuer, &other_subject));
        }
        let other_key = OwnerDigestKey::new(&[4; 32]).keyed(&issuer, &subject);
        let upper = unkeyed(&issuer, &subject).to_uppercase();
        for stored in [other_key.as_str(), upper.as_str(), "", "k1:", "k2:00"] {
            assert!(!key.matches(stored, &issuer, &subject), "{stored}");
        }
    }

    #[test]
    fn ops_2_14a_the_key_never_prints() {
        let key = OwnerDigestKey::new(&[0x41; 32]);
        assert_eq!(format!("{key:?}"), "OwnerDigestKey { .. }");
    }
}
