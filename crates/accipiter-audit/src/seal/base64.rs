//! Base64 with padding (RFC 4648, section 4), the form of the signature of a seal (AUD-7.1a),
//! and base64url without padding (section 5), the form of the `x` of a public seal key
//! (RFC 8037, AUD-8.3b). Written here as a format, not a primitive (TEC-2.2).

/// The alphabet of RFC 4648, table 1.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` in base64url without padding (RFC 4648, section 5).
pub(crate) fn encode_url(bytes: &[u8]) -> String {
    encode(bytes)
        .trim_end_matches('=')
        .chars()
        .map(|character| match character {
            '+' => '-',
            '/' => '_',
            other => other,
        })
        .collect()
}

/// The bytes of `text` in standard base64 with padding; `None` for any other text.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let body = text.trim_end_matches('=');
    if text.len() - body.len() > 2 {
        return None;
    }
    let bytes = decode_unpadded(body)?;
    (encode(&bytes) == text).then_some(bytes)
}

/// The bytes of `text` in base64url without padding; `None` for any other text.
pub(crate) fn decode_url(text: &str) -> Option<Vec<u8>> {
    let standard: String = text
        .chars()
        .map(|character| match character {
            '-' => '+',
            '_' => '/',
            '+' | '/' | '=' => '!',
            other => other,
        })
        .collect();
    let bytes = decode_unpadded(&standard)?;
    (encode_url(&bytes) == text).then_some(bytes)
}

/// The bytes of the standard alphabet in `text`, without padding.
fn decode_unpadded(text: &str) -> Option<Vec<u8>> {
    let sextets = text
        .bytes()
        .map(|byte| ALPHABET.iter().position(|letter| *letter == byte))
        .collect::<Option<Vec<usize>>>()?;
    if sextets.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(sextets.len() * 3 / 4);
    for chunk in sextets.chunks(4) {
        let mut bits = 0_u32;
        for sextet in chunk {
            bits = (bits << 6) | u32::try_from(*sextet).ok()?;
        }
        bits <<= 6 * (4 - chunk.len());
        let [_, first, second, third] = bits.to_be_bytes();
        bytes.extend([first, second, third].into_iter().take(chunk.len() - 1));
    }
    Some(bytes)
}

/// `bytes` in standard base64 with padding.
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
        for (position, sextet) in sextets.iter().enumerate() {
            let symbol = ALPHABET.get(usize::from(*sextet)).copied();
            match symbol {
                Some(symbol) if position <= chunk.len() => text.push(char::from(symbol)),
                _ => text.push('='),
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{decode, decode_url, encode, encode_url};

    #[test]
    fn aud_7_1a_the_vectors_of_rfc_4648_with_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, expected) in vectors {
            assert_eq!(encode(input.as_bytes()), expected);
        }
        assert_eq!(encode(&[0xfb, 0xff]), "+/8=");
        for (input, expected) in vectors {
            assert_eq!(decode(expected).unwrap(), input.as_bytes());
            let url = encode_url(input.as_bytes());
            assert_eq!(url, expected.trim_end_matches('='));
            assert_eq!(decode_url(&url).unwrap(), input.as_bytes());
        }
        assert_eq!(encode_url(&[0xfb, 0xff]), "-_8");
        assert_eq!(decode_url("-_8").unwrap(), [0xfb, 0xff]);
        for invalid in ["Zg=", "Zg", "Z===", "Zm9v!"] {
            assert_eq!(decode(invalid), None, "{invalid}");
        }
        assert_eq!(decode_url("+/8"), None);
        assert_eq!(decode_url("Zg=="), None);
    }
}
