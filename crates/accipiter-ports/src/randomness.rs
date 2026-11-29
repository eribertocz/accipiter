//! The randomness interface: the only way the workspace obtains random bytes (ENG-4.2).
//!
//! In 0.1.0 only the deterministic test implementation exists. The real implementation needs
//! `aws-lc-rs` (TEC-3.1) and arrives with its first user, in 0.2.0.

mod seeded;

pub use seeded::SeededRandomness;

/// A source of random bytes.
///
/// Every crate that needs randomness receives a `Randomness`; none generates it itself
/// (ENG-4.2). With the same randomness, the output is the same (ENG-4.1).
pub trait Randomness: Send + Sync {
    /// Fills `buffer` with random bytes, overwriting all of it.
    ///
    /// # Errors
    ///
    /// None in 0.1.0: the test implementation cannot fail. Whether the real implementation of
    /// 0.2.0 needs a typed error is decided with it.
    fn fill(&self, buffer: &mut [u8]);
}
