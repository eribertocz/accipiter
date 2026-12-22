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

/// The value of the base64url symbol `symbol`, or `None` outside the alphabet.
fn sextet(symbol: u8) -> Option<u8> {
    match symbol {
        b'A'..=b'Z' => Some(symbol - b'A'),
        b'a'..=b'z' => Some(symbol - b'a' + 26),
        b'0'..=b'9' => Some(symbol - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

/// Whether `text` reads as base64url without padding: symbols of the alphabet only, and a length
/// that some bytes encode to (never one symbol more than a multiple of four).
pub(crate) fn is_text(text: &str) -> bool {
    text.len() % 4 != 1 && text.bytes().all(|symbol| sextet(symbol).is_some())
}

/// The bytes `text` encodes, or `None` unless `text` is exactly what [`encode`] writes for them:
/// base64url without padding, with every unused bit of its last symbol zero (RFC 4648, section
/// 3.5). So any change of a symbol changes the bytes or fails.
pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    if !is_text(text) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.as_bytes().chunks(4) {
        let values = chunk
            .iter()
            .map(|symbol| sextet(*symbol))
            .collect::<Option<Vec<u8>>>()?;
        let bits = values
            .iter()
            .fold(0_u32, |bits, value| (bits << 6) | u32::from(*value));
        let width = values.len() * 6;
        let whole = width / 8 * 8;
        let unused = width - whole;
        if bits & ((1 << unused) - 1) != 0 {
            return None;
        }
        let bits = bits >> unused;
        for index in (0..whole / 8).rev() {
            bytes.push(u8::try_from((bits >> (index * 8)) & 0xff).ok()?);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{decode, encode, is_text};

    #[test]
    fn rcp_6_2a_decoding_reverses_encoding_and_refuses_any_other_text() {
        for bytes in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(
                decode(&encode(bytes.as_bytes())),
                Some(bytes.as_bytes().to_vec())
            );
        }
        assert_eq!(decode("-_8"), Some(vec![0xfb, 0xff]));
        for text in ["Zh", "Zm9", "Zm9vY", "Zm9v=", "Zm+v", "Zm/v"] {
            assert_eq!(decode(text), None, "{text}");
        }
        assert!(is_text("Zh"));
        assert!(!is_text("Zm9vY"));
        assert!(!is_text("Zm9v="));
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
