//! The identifier of a Mergus manifest (MG-REQ-0253.5, MG-REQ-0253.8).

use std::fmt;

/// The number of characters of an identifier.
const LENGTH: usize = 32;

/// The identifier of a manifest: 32 lower-case hexadecimal characters, not all zero.
///
/// Its characters are only digits and `a` to `f`, so it is always one segment of an object key.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ManifestId(String);

impl ManifestId {
    /// The identifier `text`, or `None` when it is not 32 lower-case hexadecimal characters or
    /// is all zero.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let hexadecimal = text.len() == LENGTH
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        let all_zero = text.bytes().all(|byte| byte == b'0');
        (hexadecimal && !all_zero).then(|| Self(text.to_owned()))
    }

    /// The identifier as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ManifestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ManifestId")
            .field(&self.as_str())
            .finish()
    }
}

impl fmt::Display for ManifestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_6_2_a_manifest_identifier_is_32_lower_case_hexadecimal_characters() {
        let id = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap();
        assert_eq!(id.to_string(), "4bf92f3577b34da6a3ce929d0e0e4736");
        for text in [
            "",
            "00000000000000000000000000000000",
            "4BF92F3577B34DA6A3CE929D0E0E4736",
            "4bf92f3577b34da6a3ce929d0e0e473",
            "4bf92f3577b34da6a3ce929d0e0e47366",
            "4bf92f3577b34da6a3ce929d0e0e473g",
            "../../../../../../../../etc/pass",
        ] {
            assert_eq!(ManifestId::new(text), None, "{text:?}");
        }
    }
}
