//! Validated names of the identity: issuer identifier, subject and lane.

use std::fmt;

/// The longest issuer identifier, in characters (IDN-7.6).
const ISSUER_ID_MAXIMUM: usize = 32;

/// The longest subject, in characters (IDN-3.10).
const SUBJECT_MAXIMUM: usize = 200;

/// A name is empty or longer than its maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    /// The name is empty.
    Empty,
    /// The name has more characters than allowed.
    TooLong,
}

fn checked(text: String, maximum: usize) -> Result<String, NameError> {
    if text.is_empty() {
        Err(NameError::Empty)
    } else if text.chars().count() > maximum {
        Err(NameError::TooLong)
    } else {
        Ok(text)
    }
}

/// The internal identifier of an issuer: 1 to 32 characters (IDN-7.6).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IssuerId(String);

impl IssuerId {
    /// Validates an issuer identifier.
    ///
    /// # Errors
    ///
    /// [`NameError`] when it is empty or longer than 32 characters.
    pub fn new(text: String) -> Result<Self, NameError> {
        checked(text, ISSUER_ID_MAXIMUM).map(Self)
    }

    /// Returns the identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IssuerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The `sub` of a token: 1 to 200 characters (IDN-3.10).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subject(String);

impl Subject {
    /// Validates a subject.
    ///
    /// # Errors
    ///
    /// [`NameError`] when it is empty or longer than 200 characters.
    pub fn new(text: String) -> Result<Self, NameError> {
        checked(text, SUBJECT_MAXIMUM).map(Self)
    }

    /// Returns the subject.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name of a lane. The limits rules give lanes their meaning.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lane(String);

impl Lane {
    /// Validates a lane name.
    ///
    /// # Errors
    ///
    /// [`NameError::Empty`] when it is empty.
    pub fn new(text: String) -> Result<Self, NameError> {
        checked(text, usize::MAX).map(Self)
    }

    /// Returns the lane name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_7_6_issuer_id_has_at_most_32_characters() {
        assert!(IssuerId::new("a".repeat(32)).is_ok());
        assert_eq!(IssuerId::new("a".repeat(33)), Err(NameError::TooLong));
        assert_eq!(IssuerId::new(String::new()), Err(NameError::Empty));
    }

    #[test]
    fn idn_3_10_subject_has_1_to_200_characters() {
        assert!(Subject::new("é".repeat(200)).is_ok());
        assert_eq!(Subject::new("é".repeat(201)), Err(NameError::TooLong));
        assert_eq!(Subject::new(String::new()), Err(NameError::Empty));
    }
}
