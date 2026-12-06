//! A secret the engine receives in memory and that nothing prints (EXD-4.3, IDN-1.7).

use serde::{Deserialize, Serialize};

/// The text of a secret, such as the key of an encrypted source (EXD-4.13). Its `Debug` form
/// shows no part of it, and it is handed to the engine only inside the statement that attaches
/// the source, never written to a file or a log (EXD-4.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    /// The secret `text`.
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self(text)
    }

    /// The text, for the engine only.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretText(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_4_3_a_secret_is_never_printed() {
        let secret = SecretText::new("key-material-1234".to_owned());
        assert_eq!(format!("{secret:?}"), "SecretText(..)");
        assert_eq!(secret.expose(), "key-material-1234");
    }
}
