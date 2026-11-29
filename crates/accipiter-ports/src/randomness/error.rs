//! The failure of a source of random bytes.

use std::fmt;

/// A source of random bytes could not produce them.
///
/// It is an unexpected internal failure, so its code is `ACC_INTERNAL` (ERR-1.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomnessError;

impl RandomnessError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> &'static str {
        "ACC_INTERNAL"
    }
}

impl fmt::Display for RandomnessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the source of random bytes failed")
    }
}

impl std::error::Error for RandomnessError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eng_4_2_randomness_error_has_the_internal_code() {
        assert_eq!(RandomnessError.code(), "ACC_INTERNAL");
        assert_eq!(
            RandomnessError.to_string(),
            "the source of random bytes failed"
        );
    }
}
