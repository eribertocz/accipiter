//! The encryption of a spool (LIM-7.2a): AES-256-GCM in parts, under a key drawn for that spool
//! that exists only in memory. The nonce of a part is its place in the spool, so no nonce is
//! used twice with a key, and a part read in another place does not open.

use std::fmt;

use accipiter_ports::Randomness;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

/// The bytes of the tag that follows the ciphertext of a part.
#[cfg(test)]
pub(super) const TAG: usize = 16;

/// The key of one spool.
pub(super) struct SpoolKey(LessSafeKey);

impl SpoolKey {
    /// A key drawn from `randomness`; `None` when none can be drawn.
    pub(super) fn draw(randomness: &dyn Randomness) -> Option<Self> {
        let mut bytes = [0_u8; 32];
        let key = randomness
            .fill(&mut bytes)
            .ok()
            .and_then(|()| UnboundKey::new(&AES_256_GCM, &bytes).ok());
        bytes.fill(0);
        std::hint::black_box(&mut bytes);
        key.map(|key| Self(LessSafeKey::new(key)))
    }

    /// Encrypts `part`, the one at `place` in the spool, and adds its tag.
    pub(super) fn seal(&self, place: u64, part: &mut Vec<u8>) -> Option<()> {
        self.0
            .seal_in_place_append_tag(nonce(place), Aad::empty(), part)
            .ok()
    }

    /// Decrypts `part`, the one at `place` in the spool, and removes its tag; `None` when it is
    /// not what was written there.
    pub(super) fn open(&self, place: u64, part: &mut Vec<u8>) -> Option<()> {
        let opened = self.0.open_in_place(nonce(place), Aad::empty(), part);
        let length = opened.ok()?.len();
        part.truncate(length);
        Some(())
    }
}

/// The nonce of the part at `place`.
fn nonce(place: u64) -> Nonce {
    let mut bytes = [0_u8; NONCE_LEN];
    let (_, end) = bytes.split_at_mut(NONCE_LEN - size_of::<u64>());
    end.copy_from_slice(&place.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

impl fmt::Debug for SpoolKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SpoolKey(..)")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use accipiter_ports::SeededRandomness;

    use super::*;

    #[test]
    fn lim_7_2a_a_part_opens_only_with_its_key_and_in_its_place() {
        let randomness = SeededRandomness::new(1);
        let (key, other) = (
            SpoolKey::draw(&randomness).unwrap(),
            SpoolKey::draw(&randomness).unwrap(),
        );
        let mut sealed = b"twelve rows".to_vec();
        key.seal(3, &mut sealed).unwrap();
        assert_eq!(sealed.len(), 11 + TAG);
        assert_eq!(other.open(3, &mut sealed.clone()), None);
        assert_eq!(key.open(4, &mut sealed.clone()), None);
        let mut changed = sealed.clone();
        changed[0] ^= 1;
        assert_eq!(key.open(3, &mut changed), None);
        key.open(3, &mut sealed).unwrap();
        assert_eq!(sealed, b"twelve rows");
    }

    #[test]
    fn lim_7_2a_no_place_shares_its_nonce() {
        let places = [0, 1, 255, 256, u64::from(u32::MAX) + 1, u64::MAX];
        let nonces: BTreeSet<[u8; NONCE_LEN]> =
            places.iter().map(|place| *nonce(*place).as_ref()).collect();
        assert_eq!(nonces.len(), places.len());
    }

    #[test]
    fn lim_7_2a_two_spools_never_share_a_key_and_no_form_shows_it() {
        let randomness = SeededRandomness::new(2);
        let sealed: BTreeSet<Vec<u8>> = (0..20)
            .map(|_| {
                let mut part = b"the same part".to_vec();
                let key = SpoolKey::draw(&randomness).unwrap();
                key.seal(0, &mut part).unwrap();
                assert_eq!(format!("{key:?}"), "SpoolKey(..)");
                part
            })
            .collect();
        assert_eq!(sealed.len(), 20);
    }
}
