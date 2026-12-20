//! The deterministic test randomness, built on the `SplitMix64` generator.

use std::sync::{Mutex, PoisonError};

use super::{Randomness, RandomnessError};

/// The increment of `SplitMix64` (Steele, Lea and Flood, 2014), the golden-ratio constant.
const GOLDEN_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// Randomness for tests: `SplitMix64` from a seed, so the same seed gives the same bytes on every
/// platform (ENG-4.1).
///
/// Each output of the generator gives eight bytes, in little-endian order. A fill whose length is
/// not a multiple of eight uses the first bytes of the next output and discards the rest, so the
/// bytes depend on how the fills are split. A fill never fails.
#[derive(Debug)]
pub struct SeededRandomness {
    state: Mutex<u64>,
}

impl SeededRandomness {
    /// Creates a source whose bytes are fully determined by `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            state: Mutex::new(seed),
        }
    }
}

/// Advances the `SplitMix64` state and returns its next output.
fn next_output(state: &mut u64) -> u64 {
    *state = state.wrapping_add(GOLDEN_GAMMA);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

impl Randomness for SeededRandomness {
    fn fill(&self, buffer: &mut [u8]) -> Result<(), RandomnessError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for chunk in buffer.chunks_mut(8) {
            let bytes = next_output(&mut state).to_le_bytes();
            for (target, byte) in chunk.iter_mut().zip(bytes) {
                *target = byte;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(randomness: &SeededRandomness, count: usize) -> Vec<u64> {
        let mut buffer = vec![0; count * 8];
        randomness.fill(&mut buffer).unwrap();
        buffer
            .chunks(8)
            .map(|chunk| u64::from_le_bytes(chunk.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn eng_4_1_generator_matches_published_values() {
        // The test values of the reference `SplitMix64` for the seed 1234567.
        let expected = [
            6_457_827_717_110_365_317,
            3_203_168_211_198_807_973,
            9_817_491_932_198_370_423,
            4_593_380_528_125_082_431,
            16_408_922_859_458_223_821,
        ];
        assert_eq!(outputs(&SeededRandomness::new(1_234_567), 5), expected);
    }

    #[test]
    fn eng_4_1_same_seed_gives_same_bytes() {
        let mut first = [0; 37];
        let mut second = [0; 37];
        SeededRandomness::new(42).fill(&mut first).unwrap();
        SeededRandomness::new(42).fill(&mut second).unwrap();
        assert_eq!(first, second);
        assert_ne!(first, [0; 37]);
    }

    #[test]
    fn eng_4_1_partial_fill_uses_first_bytes_of_next_output() {
        let mut whole = [0; 8];
        let mut partial = [0; 3];
        SeededRandomness::new(7).fill(&mut whole).unwrap();
        SeededRandomness::new(7).fill(&mut partial).unwrap();
        assert_eq!(partial, whole[..3]);
    }

    #[test]
    fn eng_4_3_equal_seeds_give_equal_output_over_many_seeds() {
        let mut seed: u64 = 0;
        for case in 0..2_000_usize {
            seed = next_output(&mut seed);
            let length = case % 67;
            let mut first = vec![0; length];
            let mut second = vec![0; length];
            let one = SeededRandomness::new(seed);
            let other = SeededRandomness::new(seed);
            for _ in 0..3 {
                one.fill(&mut first).unwrap();
                other.fill(&mut second).unwrap();
                assert_eq!(first, second, "seed {seed}, length {length}");
            }
        }
    }

    #[test]
    fn eng_4_3_different_seeds_give_different_output() {
        let mut first = [0; 16];
        let mut second = [0; 16];
        SeededRandomness::new(1).fill(&mut first).unwrap();
        SeededRandomness::new(2).fill(&mut second).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn eng_2_7_randomness_is_used_through_its_interface() {
        let randomness: Box<dyn Randomness> = Box::new(SeededRandomness::new(9));
        let mut buffer = [0; 4];
        randomness.fill(&mut buffer).unwrap();
        assert_ne!(buffer, [0; 4]);
    }
}
