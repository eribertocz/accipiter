//! The real randomness, from the cryptographic generator of `aws-lc-rs` (TEC-3.1).
//!
//! This file is the only code of the workspace allowed to generate randomness (ENG-4.2); the
//! `boundaries` check enforces it.

use super::{Randomness, RandomnessError};

/// The cryptographically secure random generator of the operating system, through `aws-lc-rs`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRandomness;

impl SystemRandomness {
    /// Creates the system source of random bytes.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Randomness for SystemRandomness {
    fn fill(&self, buffer: &mut [u8]) -> Result<(), RandomnessError> {
        aws_lc_rs::rand::fill(buffer).map_err(|_| RandomnessError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eng_4_2_system_randomness_fills_and_two_fills_differ() {
        let randomness = SystemRandomness::new();
        let mut first = [0; 32];
        let mut second = [0; 32];
        randomness.fill(&mut first).unwrap();
        randomness.fill(&mut second).unwrap();
        assert_ne!(first, second);
        assert_ne!(first, [0; 32]);
    }

    #[test]
    fn eng_4_2_system_randomness_is_used_through_its_interface() {
        let randomness: Box<dyn Randomness> = Box::new(SystemRandomness::new());
        let mut buffer = [0; 32];
        assert_eq!(randomness.fill(&mut buffer), Ok(()));
    }
}
