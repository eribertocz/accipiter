//! The identifier of a request: a UUID version 7 (RFC 9562), assigned in stage 1 (REC-3.1).
//!
//! This type only builds, checks and renders the identifier. Generating one needs the clock and
//! randomness, which live in `accipiter-ports` (ENG-2, ENG-4.2).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::text::ValueError;

/// The version field of a UUID version 7 (RFC 9562, section 5.7).
const VERSION_SEVEN: usize = 7;

/// The text of the canonical form: lower-case hexadecimal digits in the groups 8-4-4-4-12.
const CANONICAL_LENGTH: usize = 36;

/// The constraint a value fails when it is not a request identifier.
const CONSTRAINT: &str = "a UUID version 7 in lower-case hyphenated form";

/// The identifier of one request: a UUID version 7 with the variant of RFC 9562 (REC-3.1).
///
/// Its text is the lower-case hyphenated form, such as
/// `01890a5d-ac96-774b-bcce-b302099a8057`. Only that form is accepted.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RequestId(uuid::Uuid);

impl RequestId {
    /// Builds the identifier from its 16 bytes, in network order.
    ///
    /// # Errors
    ///
    /// [`ValueError`] when the bytes are not a UUID version 7 with the variant of RFC 9562.
    pub fn from_bytes(bytes: [u8; 16]) -> Result<Self, ValueError> {
        let value = uuid::Uuid::from_bytes(bytes);
        let is_version_seven = value.get_version_num() == VERSION_SEVEN;
        let is_rfc_variant = value.get_variant() == uuid::Variant::RFC4122;
        if is_version_seven && is_rfc_variant {
            Ok(Self(value))
        } else {
            Err(ValueError::new(CONSTRAINT))
        }
    }

    /// Reads the identifier from its lower-case hyphenated form.
    ///
    /// # Errors
    ///
    /// [`ValueError`] when `text` is not in that form, or is not a UUID version 7 with the
    /// variant of RFC 9562.
    pub fn parse(text: &str) -> Result<Self, ValueError> {
        if !is_canonical_form(text) {
            return Err(ValueError::new(CONSTRAINT));
        }
        let value = uuid::Uuid::try_parse(text).map_err(|_| ValueError::new(CONSTRAINT))?;
        Self::from_bytes(value.into_bytes())
    }

    /// The 16 bytes of the identifier, in network order.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    /// The Unix time in milliseconds the identifier carries in its first 48 bits.
    #[must_use]
    pub fn unix_milliseconds(&self) -> u64 {
        self.as_bytes()[..6]
            .iter()
            .fold(0, |total, byte| (total << 8) | u64::from(*byte))
    }
}

/// Tells whether `text` has the shape of the lower-case hyphenated form.
fn is_canonical_form(text: &str) -> bool {
    text.len() == CANONICAL_LENGTH
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
}

impl fmt::Display for RequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), formatter)
    }
}

impl fmt::Debug for RequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("RequestId")
            .field(&self.to_string())
            .finish()
    }
}

impl FromStr for RequestId {
    type Err = ValueError;

    fn from_str(text: &str) -> Result<Self, ValueError> {
        Self::parse(text)
    }
}

impl TryFrom<String> for RequestId {
    type Error = ValueError;

    fn try_from(text: String) -> Result<Self, ValueError> {
        Self::parse(&text)
    }
}

impl From<RequestId> for String {
    fn from(value: RequestId) -> Self {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 9562, appendix A.6: a UUID version 7.
    const EXAMPLE: &str = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f";

    #[test]
    fn rec_3_1_parses_and_renders_the_lower_case_hyphenated_form() {
        let identifier = RequestId::parse(EXAMPLE).unwrap();
        assert_eq!(identifier.to_string(), EXAMPLE);
        assert_eq!(String::from(identifier), EXAMPLE);
        assert_eq!(
            format!("{identifier:?}"),
            format!("RequestId(\"{EXAMPLE}\")")
        );
        assert_eq!(identifier.unix_milliseconds(), 0x017F_22E2_79B0);
    }

    #[test]
    fn rec_3_1_bytes_round_trip() {
        let identifier = RequestId::parse(EXAMPLE).unwrap();
        let rebuilt = RequestId::from_bytes(*identifier.as_bytes()).unwrap();
        assert_eq!(rebuilt, identifier);
    }

    #[test]
    fn rec_3_1_other_versions_are_rejected() {
        for version in [0_u8, 1, 2, 3, 4, 5, 6, 8, 15] {
            let mut bytes = *RequestId::parse(EXAMPLE).unwrap().as_bytes();
            bytes[6] = (version << 4) | (bytes[6] & 0x0F);
            assert_eq!(
                RequestId::from_bytes(bytes),
                Err(ValueError::new(CONSTRAINT)),
                "version {version}"
            );
        }
        let version_four = "919108f7-52d1-4320-9bac-f847db4148a8";
        assert!(RequestId::parse(version_four).is_err());
    }

    #[test]
    fn rec_3_1_other_variants_are_rejected() {
        for variant in [0x00_u8, 0x40, 0xC0, 0xE0] {
            let mut bytes = *RequestId::parse(EXAMPLE).unwrap().as_bytes();
            bytes[8] = variant | (bytes[8] & 0x1F);
            assert!(
                RequestId::from_bytes(bytes).is_err(),
                "variant {variant:#x}"
            );
        }
    }

    #[test]
    fn rec_3_1_only_the_lower_case_hyphenated_form_is_accepted() {
        for text in [
            "017F22E2-79B0-7CC3-98C4-DC0C0C07398F",
            "017f22e279b07cc398c4dc0c0c07398f",
            "{017f22e2-79b0-7cc3-98c4-dc0c0c07398f}",
            "urn:uuid:017f22e2-79b0-7cc3-98c4-dc0c0c07398f",
            "017f22e2-79b0-7cc3-98c4-dc0c0c07398",
            "017f22e2-79b0-7cc3-98c4-dc0c0c07398g",
            "017f22e2+79b0-7cc3-98c4-dc0c0c07398f",
            "",
        ] {
            assert!(RequestId::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn rec_3_1_serializes_as_its_text() {
        let identifier = RequestId::parse(EXAMPLE).unwrap();
        let json = serde_json::to_string(&identifier).unwrap();
        assert_eq!(json, format!("\"{EXAMPLE}\""));
        assert_eq!(
            serde_json::from_str::<RequestId>(&json).unwrap(),
            identifier
        );
        let upper = format!("\"{}\"", EXAMPLE.to_uppercase());
        assert!(serde_json::from_str::<RequestId>(&upper).is_err());
    }
}
