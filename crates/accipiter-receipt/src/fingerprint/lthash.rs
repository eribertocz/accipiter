//! The `LtHash32` sum and its element hash (RCP-3.3b, steps 1 and 2; TEC-4.2).
//!
//! The sum is lane-wise addition modulo 2^32, never exclusive-or nor the plain addition of
//! 256-bit hashes (RCP-3.4). The element hash is SHA-384 and AES-256 in counter mode, both from
//! `aws-lc-rs`; nothing cryptographic is written here (TEC-2.2, TEC-3.1).

use aws_lc_rs::cipher::{AES_256, EncryptingKey, EncryptionContext, UnboundCipherKey};
use aws_lc_rs::digest::{Context, SHA384};
use aws_lc_rs::iv::FixedLength;

use super::FingerprintError;

/// The number of 32-bit lanes of the sum.
pub(super) const LANES: usize = 1024;

/// The bytes of one element hash and of the sum.
const LANE_BYTES: usize = LANES * 4;

/// What precedes the encoded row in the seed of its element hash: the name of the algorithm.
const DOMAIN: &[u8] = b"acc-fp2";

/// The bytes of the seed that are the key of AES-256; the rest is the first counter block.
const KEY_BYTES: usize = 32;

/// The bytes of a counter block of AES.
const COUNTER_BYTES: usize = 16;

/// The `LtHash32` sum of the element hashes of the rows added so far.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct LtHash32 {
    lanes: [u32; LANES],
}

impl LtHash32 {
    /// The sum of no element: 1024 zeros.
    pub(super) const fn empty() -> Self {
        Self { lanes: [0; LANES] }
    }

    /// Adds the element hash of one encoded row, lane by lane, modulo 2^32.
    pub(super) fn add(&mut self, encoded_row: &[u8]) -> Result<(), FingerprintError> {
        let expanded = element_hash(encoded_row)?;
        for (lane, chunk) in self.lanes.iter_mut().zip(expanded.as_chunks::<4>().0) {
            *lane = lane.wrapping_add(u32::from_le_bytes(*chunk));
        }
        Ok(())
    }

    /// The 4096 bytes of the sum: each lane in little-endian order.
    pub(super) fn to_bytes(&self) -> [u8; LANE_BYTES] {
        let mut bytes = [0_u8; LANE_BYTES];
        for (chunk, lane) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(self.lanes) {
            *chunk = lane.to_le_bytes();
        }
        bytes
    }
}

/// The element hash of one encoded row: the key stream whose key and first counter block are the
/// SHA-384 of the text `acc-fp2` and the row.
fn element_hash(encoded_row: &[u8]) -> Result<[u8; LANE_BYTES], FingerprintError> {
    let mut digest = Context::new(&SHA384);
    digest.update(DOMAIN);
    digest.update(encoded_row);
    let seed = digest.finish();
    let (key, rest) = seed
        .as_ref()
        .split_first_chunk::<KEY_BYTES>()
        .ok_or(FingerprintError::ElementHash)?;
    let counter = rest
        .first_chunk::<COUNTER_BYTES>()
        .ok_or(FingerprintError::ElementHash)?;
    key_stream(key, counter)
}

/// 4096 bytes of the key stream of AES-256 in counter mode: as many zero bytes, encrypted from the
/// counter block `counter` on.
fn key_stream(
    key: &[u8; KEY_BYTES],
    counter: &[u8; COUNTER_BYTES],
) -> Result<[u8; LANE_BYTES], FingerprintError> {
    let mut stream = [0_u8; LANE_BYTES];
    let counter = EncryptionContext::Iv128(FixedLength::from(counter));
    UnboundCipherKey::new(&AES_256, key)
        .and_then(EncryptingKey::ctr)
        .and_then(|key| key.less_safe_encrypt(&mut stream, counter))
        .map_err(|_| FingerprintError::ElementHash)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_3_4_sum_is_lane_wise_addition_modulo_two_to_the_32() {
        let mut once = LtHash32::empty();
        once.add(b"row").unwrap();
        let mut twice = once.clone();
        twice.add(b"row").unwrap();
        for (lane, doubled) in once.lanes.iter().zip(twice.lanes) {
            assert_eq!(doubled, lane.wrapping_add(*lane));
        }
        let double = twice.to_bytes();
        assert_ne!(
            double, [0; LANE_BYTES],
            "exclusive-or would cancel a repeated row"
        );
    }

    #[test]
    fn rcp_3_3b_sum_of_no_element_is_zero_lanes() {
        assert_eq!(LtHash32::empty().to_bytes(), [0; LANE_BYTES]);
    }

    /// Each counter block, from `counter` on, encrypted by itself.
    fn encrypted_counters(key: &[u8], counter: u128) -> Vec<u8> {
        let mut blocks: Vec<u8> = (0..LANE_BYTES / COUNTER_BYTES)
            .flat_map(|block| counter.wrapping_add(block as u128).to_be_bytes())
            .collect();
        let key = UnboundCipherKey::new(&AES_256, key).unwrap();
        EncryptingKey::ecb(key)
            .unwrap()
            .encrypt(&mut blocks)
            .unwrap();
        blocks
    }

    #[test]
    fn rcp_3_3b_element_hash_is_aes_256_ctr_under_the_sha_384_of_the_row() {
        let seed = aws_lc_rs::digest::digest(&SHA384, b"acc-fp2row");
        let (key, counter) = seed.as_ref().split_at(32);
        let counter = u128::from_be_bytes(counter.try_into().unwrap());
        let expected = encrypted_counters(key, counter);
        assert_eq!(element_hash(b"row").unwrap().as_slice(), expected);
    }

    #[test]
    fn rcp_3_3b_the_counter_increases_modulo_two_to_the_128() {
        // No seed is known that starts near a carry, so the counter is given here.
        for counter in [u128::MAX - 1, u128::from(u32::MAX), u128::from(u64::MAX)] {
            let stream = key_stream(&[7; 32], &counter.to_be_bytes()).unwrap();
            assert_eq!(stream.as_slice(), encrypted_counters(&[7; 32], counter));
        }
    }
}
