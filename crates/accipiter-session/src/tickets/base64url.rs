//! Base64url without padding (RFC 4648, section 5), as JWS and JWK use it (RFC 7515,
//! section 2). Written here as a format, not a primitive (TEC-2.2).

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

/// The value of one symbol of the alphabet.
fn sextet(symbol: u8) -> Option<u32> {
    ALPHABET
        .iter()
        .position(|candidate| *candidate == symbol)
        .and_then(|position| u32::try_from(position).ok())
}

/// The bytes of `text`, or `None` when it is not base64url without padding: a symbol outside
/// the alphabet, a length that leaves one symbol alone, or bits left over that are not zero, so
/// that each byte string has exactly one text.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    let mut bits = 0_u32;
    let mut count = 0_u32;
    for symbol in text.bytes() {
        bits = (bits << 6) | sextet(symbol)?;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).ok()?);
            bits &= (1 << count) - 1;
        }
    }
    (bits == 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn ses_2_1_the_vectors_of_rfc_4648_without_padding() {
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
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
        assert_eq!(decode("-_8").unwrap(), [0xfb, 0xff]);
    }

    #[test]
    fn ses_2_10_padding_other_alphabets_and_stray_bits_are_not_base64url() {
        for text in ["Zg==", "Zm9v+", "Zm9v/", "Z", "Zh", "Zm9 v", "Zm9vY"] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}
