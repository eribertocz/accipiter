//! Standard base64 with padding (RFC 4648, section 4), as the sealed part and the period keys
//! write their nonces and ciphertexts (AUD-5.2a, AUD-5.2b). Written here as a format, not a
//! primitive (TEC-2.2).

/// The alphabet of RFC 4648, table 1.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` in standard base64, with padding.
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

/// The value of one symbol of the alphabet.
fn sextet(symbol: u8) -> Option<u32> {
    ALPHABET
        .iter()
        .position(|candidate| *candidate == symbol)
        .and_then(|position| u32::try_from(position).ok())
}

/// The bytes of `text`, or `None` when it is not standard base64 with padding: a length that is
/// not a multiple of four, a symbol outside the alphabet, padding out of place, or bits left
/// over that are not zero, so that each byte string has exactly one text.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let unpadded = text.trim_end_matches('=');
    if text.len() - unpadded.len() > 2 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let mut bits = 0_u32;
    let mut count = 0_u32;
    for symbol in unpadded.bytes() {
        bits = (bits << 6) | sextet(symbol)?;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).ok()?);
            bits &= (1 << count) - 1;
        }
    }
    (bits == 0 && count < 6).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn aud_5_2b_the_vectors_of_rfc_4648_with_padding() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
        assert_eq!(encode(&[0xfb, 0xff]), "+/8=");
        assert_eq!(decode("+/8=").unwrap(), [0xfb, 0xff]);
    }

    #[test]
    fn aud_5_2b_other_alphabets_missing_padding_and_stray_bits_are_refused() {
        for text in [
            "Zg", "Zm9v-_8=", "Zh==", "Z===", "Zm=v", "Zm9 v", "Zg==Zg==",
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
