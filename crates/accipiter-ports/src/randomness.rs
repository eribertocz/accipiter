//! The randomness interface: the only way the workspace obtains random bytes (ENG-4.2).
//!
//! [`SystemRandomness`] is the real implementation and [`SeededRandomness`] the deterministic
//! one for tests.

mod error;
mod seeded;
mod system;

pub use error::RandomnessError;
pub use seeded::SeededRandomness;
pub use system::SystemRandomness;

/// A source of random bytes.
///
/// Every crate that needs randomness receives a `Randomness`; none generates it itself
/// (ENG-4.2). With the same randomness, the output is the same (ENG-4.1).
pub trait Randomness: Send + Sync {
    /// Fills `buffer` with random bytes, overwriting all of it.
    ///
    /// # Errors
    ///
    /// [`RandomnessError`] when the source cannot produce random bytes. The content of `buffer`
    /// is then unspecified and MUST NOT be used.
    fn fill(&self, buffer: &mut [u8]) -> Result<(), RandomnessError>;
}
