//! The version of a registered model: its `model_hash` (ADM-3.2).

use std::fmt;

/// The number of hexadecimal digits of a `model_hash`.
const DIGITS: usize = 64;

/// The version of a model: the `model_hash` Menura gives it, 64 lowercase hexadecimal digits
/// (ADM-3.2). It is also a segment of an object key, so it never names anything else.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelVersion(String);

impl ModelVersion {
    /// The version `text`, or `None` when it is not 64 lowercase hexadecimal digits.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = text.len() == DIGITS
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        valid.then(|| Self(text.to_owned()))
    }

    /// The version as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ModelVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_3_2_a_version_is_a_model_hash() {
        let hash = "0123456789abcdef".repeat(4);
        assert_eq!(ModelVersion::new(&hash).unwrap().as_str(), hash);
        for text in [
            String::new(),
            "0123456789ABCDEF".repeat(4),
            "0".repeat(63),
            "0".repeat(65),
            format!("{}/", "0".repeat(63)),
        ] {
            assert_eq!(ModelVersion::new(&text), None, "{text}");
        }
    }
}
