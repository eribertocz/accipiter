//! Base64url without padding (RFC 4648, section 5), as JWS and JWK use it (RFC 7515, section 2).
//! Written here as a format, not a primitive (TEC-2.2).

/// The alphabet of RFC 4648, table 2.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// `bytes` in base64url without padding.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk.first().copied().unwrap_or(0);
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        let sextets = [
            first >> 2,
            ((first & 0x03) << 4) | (second >> 4),
            ((second & 0x0f) << 2) | (third >> 6),
            third & 0x3f,
        ];
        let symbols = sextets
            .iter()
            .take(chunk.len() + 1)
            .filter_map(|sextet| ALPHABET.get(usize::from(*sextet)));
        text.extend(symbols.map(|symbol| char::from(*symbol)));
    }
    text
}

/// The bytes of `text`, base64url without padding; `None` for a symbol outside the alphabet, a
/// length that no encoding has, or unused bits that are not zero.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for chunk in text.as_bytes().chunks(4) {
        let sextets = chunk
            .iter()
            .map(|symbol| {
                ALPHABET
                    .iter()
                    .position(|known| known == symbol)
                    .and_then(|index| u32::try_from(index).ok())
            })
            .collect::<Option<Vec<u32>>>()?;
        let word = sextets
            .iter()
            .chain(std::iter::repeat(&0))
            .take(4)
            .fold(0_u32, |word, sextet| (word << 6) | sextet);
        let [_, first, second, third] = word.to_be_bytes();
        let decoded = [first, second, third];
        let kept = chunk.len().saturating_sub(1);
        if decoded.iter().skip(kept).any(|byte| *byte != 0) {
            return None;
        }
        bytes.extend(decoded.iter().take(kept));
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn rcp_6_8a_decoding_reverses_encoding_and_refuses_other_text() {
        for bytes in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            &[0xfb, 0xff],
        ] {
            assert_eq!(decode(&encode(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!(decode("Zh"), None);
        assert_eq!(decode("Z"), None);
        assert_eq!(decode("Zm9v+"), None);
        assert_eq!(decode("Zg=="), None);
    }

    #[test]
    fn rcp_4_1_the_vectors_of_rfc_4648_without_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(encode(bytes.as_bytes()), text);
        }
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
    }
}
