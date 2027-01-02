//! The encryption of an entry and its outer form (CCH-4.1 to CCH-4.2a): a readable header with
//! the format, the identifier of the key and the nonce, and then the ciphertext with its tag.
//! No key appears in a `Debug` form, a log or an error (ENG-3.10).

use std::fmt;
use std::ops::Range;

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::ResultKey;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::json;

/// The first bytes of every entry.
const MAGIC: &[u8] = b"ACCCACHE";

/// The format of the entries this version writes and reads. Those of the format 1 carry a
/// fingerprint of another algorithm (CCH-4.2a).
pub(crate) const FORMAT: u8 = 2;

/// The text that precedes the key where its identifier is computed.
const IDENTIFIED: &[u8] = b"accipiter-cache-key";

/// The bytes of the identifier of a key.
const IDENTIFIER: usize = 8;

/// The bytes before the ciphertext.
pub(crate) const HEADER: usize = MAGIC.len() + 1 + IDENTIFIER + NONCE_LEN;

/// The bytes of the tag, after the ciphertext.
pub(crate) const TAG: usize = 16;

/// The random bytes of one entry, never used again with the same key.
pub(crate) type NonceBytes = [u8; NONCE_LEN];

/// The key that encrypts the entries of the shared tier, used for nothing else (CCH-4.1).
pub struct CacheKey {
    key: LessSafeKey,
    identifier: [u8; IDENTIFIER],
}

impl CacheKey {
    /// The key of the 32 bytes `bytes`; `None` when the cipher refuses it.
    #[must_use]
    pub fn new(bytes: &[u8; 32]) -> Option<Self> {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, bytes).ok()?);
        let hash = digest(&SHA256, &[IDENTIFIED, bytes].concat());
        let identifier = hash.as_ref().first_chunk().copied()?;
        Some(Self { key, identifier })
    }

    /// What names this key without telling anything of it (CCH-4.2a).
    pub(crate) const fn identifier(&self) -> [u8; IDENTIFIER] {
        self.identifier
    }

    /// The header of an entry encrypted with `nonce`.
    pub(crate) fn header(&self, nonce: &NonceBytes) -> Vec<u8> {
        [MAGIC, &[FORMAT], &self.identifier, nonce].concat()
    }

    /// Encrypts what follows the header in `object` as the entry of `place`, and adds its tag.
    pub(crate) fn seal(
        &self,
        object: &mut Vec<u8>,
        nonce: NonceBytes,
        place: &ResultKey,
    ) -> Option<()> {
        let nonce = Nonce::assume_unique_for_key(nonce);
        let clear = object.get_mut(HEADER..)?;
        let sealed = self
            .key
            .seal_in_place_separate_tag(nonce, associated(place)?, clear);
        object.extend_from_slice(sealed.ok()?.as_ref());
        Some(())
    }

    /// Verifies the whole `object` as the entry of `place` and decrypts it where it is; where its
    /// content is then, or `None` when anything in it is not what was written there.
    pub(crate) fn open(&self, object: &mut [u8], place: &ResultKey) -> Option<Range<usize>> {
        let (header, sealed) = object.split_at_mut_checked(HEADER)?;
        let nonce = *header.last_chunk::<NONCE_LEN>()?;
        if *header != *self.header(&nonce) {
            return None;
        }
        let nonce = Nonce::assume_unique_for_key(nonce);
        let opened = self.key.open_in_place(nonce, associated(place)?, sealed);
        let content = opened.ok()?.len();
        Some(HEADER..HEADER + content)
    }
}

impl fmt::Debug for CacheKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CacheKey(..)")
    }
}

/// What binds an entry to `place` (CCH-4.2).
fn associated(place: &ResultKey) -> Option<Aad<String>> {
    let place = json!({
        "dialect": place.partition.dialect,
        "engine_version": place.partition.engine_version,
        "format": FORMAT,
        "key": place.key,
    });
    canonical_json(&place).ok().map(Aad::from)
}

#[cfg(test)]
mod tests {
    use accipiter_ports::CachePartition;

    use super::*;

    fn place(dialect: &str, engine_version: &str, key: &str) -> ResultKey {
        ResultKey {
            partition: CachePartition {
                dialect: dialect.to_owned(),
                engine_version: engine_version.to_owned(),
            },
            key: key.to_owned(),
        }
    }

    fn sealed(key: &CacheKey, place: &ResultKey) -> Vec<u8> {
        let mut object = key.header(&[7; 12]);
        object.extend_from_slice(b"content");
        key.seal(&mut object, [7; 12], place).unwrap();
        object
    }

    #[test]
    fn cch_4_2a_the_header_is_the_text_the_format_the_key_identifier_and_the_nonce() {
        let key = CacheKey::new(&[9; 32]).unwrap();
        let object = sealed(&key, &place("a", "1", "k"));
        assert_eq!(object.len(), HEADER + 7 + TAG);
        let hash = digest(
            &SHA256,
            &[b"accipiter-cache-key".as_slice(), &[9; 32]].concat(),
        );
        let expected = [b"ACCCACHE\x02", &hash.as_ref()[..8], &[7; 12]].concat();
        assert_eq!(object[..HEADER], expected);
    }

    #[test]
    fn cch_4_2_an_entry_opens_only_in_its_place_and_with_its_key() {
        let key = CacheKey::new(&[9; 32]).unwrap();
        let written = place("a", "1", "k");
        let mut object = sealed(&key, &written);
        let content = key.open(&mut object, &written).unwrap();
        assert_eq!(&object[content], b"content");
        for other in [
            place("b", "1", "k"),
            place("a", "2", "k"),
            place("a", "1", "l"),
        ] {
            assert_eq!(key.open(&mut sealed(&key, &written), &other), None);
        }
        let other = CacheKey::new(&[8; 32]).unwrap();
        assert_eq!(other.open(&mut sealed(&key, &written), &written), None);
        assert_eq!(format!("{key:?}"), "CacheKey(..)");
    }
}
