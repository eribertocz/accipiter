//! Strict base64 decoding of RFC 4648: the standard alphabet with padding (section 4) and the
//! URL alphabet without padding (section 5). Written here as a format, not a primitive (TEC-2.2).
//!
//! Only the canonical encoding is accepted: no character outside the alphabet, no line break,
//! and the unused bits of the last character are zero (RFC 4648, section 3.5).

/// The two encodings of RFC 4648 that secret files use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Encoding {
    /// Section 4: `+` and `/`, padded with `=` to a multiple of four characters.
    StandardPadded,
    /// Section 5: `-` and `_`, without padding.
    UrlUnpadded,
}

impl Encoding {
    /// The 6-bit value of `character`, or `None` outside the alphabet.
    fn value(self, character: u8) -> Option<u8> {
        match (character, self) {
            (b'A'..=b'Z', _) => Some(character - b'A'),
            (b'a'..=b'z', _) => Some(character - b'a' + 26),
            (b'0'..=b'9', _) => Some(character - b'0' + 52),
            (b'+', Self::StandardPadded) | (b'-', Self::UrlUnpadded) => Some(62),
            (b'/', Self::StandardPadded) | (b'_', Self::UrlUnpadded) => Some(63),
            _ => None,
        }
    }
}

/// The bytes that `text` encodes in `encoding`, or `None` when `text` is not canonical.
pub(super) fn decode(text: &str, encoding: Encoding) -> Option<Vec<u8>> {
    let characters = unpadded(text.as_bytes(), encoding)?;
    if characters.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(characters.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &character in characters {
        buffer = (buffer << 6) | u32::from(encoding.value(character)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(low_byte(buffer >> bits));
            buffer &= (1 << bits) - 1;
        }
    }
    if buffer & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(bytes)
}

/// The characters of `text` without its padding, or `None` when the padding is wrong.
fn unpadded(text: &[u8], encoding: Encoding) -> Option<&[u8]> {
    match encoding {
        Encoding::UrlUnpadded => Some(text),
        Encoding::StandardPadded => {
            if !text.len().is_multiple_of(4) {
                return None;
            }
            let end = text.len() - text.iter().rev().take_while(|&&c| c == b'=').count();
            let padding = text.len() - end;
            (padding <= 2 && (padding == 0 || !end.is_multiple_of(4)))
                .then(|| text.get(..end))
                .flatten()
        }
    }
}

/// The low eight bits of `value`.
fn low_byte(value: u32) -> u8 {
    value.to_le_bytes()[0]
}

#[cfg(test)]
mod tests {
    use super::{Encoding, decode};

    /// The test vectors of RFC 4648, section 10.
    const VECTORS: [(&str, &str, &str); 7] = [
        ("", "", ""),
        ("f", "Zg==", "Zg"),
        ("fo", "Zm8=", "Zm8"),
        ("foo", "Zm9v", "Zm9v"),
        ("foob", "Zm9vYg==", "Zm9vYg"),
        ("fooba", "Zm9vYmE=", "Zm9vYmE"),
        ("foobar", "Zm9vYmFy", "Zm9vYmFy"),
    ];

    #[test]
    fn ops_4_1a_rfc_4648_vectors_decode() {
        for (plain, padded, unpadded) in VECTORS {
            let plain = plain.as_bytes();
            assert_eq!(decode(padded, Encoding::StandardPadded).unwrap(), plain);
            assert_eq!(decode(unpadded, Encoding::UrlUnpadded).unwrap(), plain);
        }
    }

    #[test]
    fn ops_4_1a_the_alphabets_are_apart() {
        assert_eq!(decode("-_8", Encoding::UrlUnpadded).unwrap(), [0xfb, 0xff]);
        assert_eq!(
            decode("+/8=", Encoding::StandardPadded).unwrap(),
            [0xfb, 0xff]
        );
        assert!(decode("+/8", Encoding::UrlUnpadded).is_none());
        assert!(decode("-_8=", Encoding::StandardPadded).is_none());
    }

    #[test]
    fn ops_4_1a_non_canonical_text_is_refused() {
        for text in ["Zh", "Zm9", "Z", "Zg=", "Zm9vY", "Zg==", "Zm 9v", "Zm9v\n"] {
            assert!(decode(text, Encoding::UrlUnpadded).is_none(), "{text:?}");
        }
        for text in [
            "Zh==", "Zg", "Zg=", "Z===", "Zm9vYg=a", "====", "Zm=v", "Zm9v\n",
        ] {
            assert!(decode(text, Encoding::StandardPadded).is_none(), "{text:?}");
        }
    }
}
