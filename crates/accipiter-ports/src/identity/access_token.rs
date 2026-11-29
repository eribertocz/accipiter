//! The raw access token, which is never shown (IDN-1.7, ENG-3.10).

use std::fmt;

/// The access token as the caller presented it.
///
/// Its [`fmt::Debug`] shows no part of the token, and it has no [`fmt::Display`] (IDN-1.7).
pub struct AccessToken {
    text: String,
}

impl AccessToken {
    /// Wraps the text of an access token.
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self { text }
    }

    /// Returns the text of the token, for the identity component only (IDN-5.3).
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AccessToken(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_1_7_debug_never_shows_the_token() {
        let token = AccessToken::new("eyJhbGciOiJFZERTQSJ9.e30.c2ln".to_owned());
        let shown = format!("{token:?}");
        assert_eq!(shown, "AccessToken(hidden)");
        assert_eq!(token.expose(), "eyJhbGciOiJFZERTQSJ9.e30.c2ln");
    }
}
