//! Base64url without padding (RFC 4648, section 5), as JWS uses it (RFC 7515, section 2).

/// The alphabet of RFC 4648, table 2.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// The text is not canonical base64url without padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError;

/// Encodes `bytes` as base64url without padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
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

fn sextet(symbol: u8) -> Result<u32, DecodeError> {
    let value = match symbol {
        b'A'..=b'Z' => symbol - b'A',
        b'a'..=b'z' => symbol - b'a' + 26,
        b'0'..=b'9' => symbol - b'0' + 52,
        b'-' => 62,
        b'_' => 63,
        _ => return Err(DecodeError),
    };
    Ok(u32::from(value))
}

/// Decodes base64url without padding.
///
/// # Errors
///
/// [`DecodeError`] for a symbol outside the alphabet (padding included), a length that no
/// encoding produces, or unused bits that are not zero (RFC 4648, section 3.5).
pub fn decode(text: &str) -> Result<Vec<u8>, DecodeError> {
    let symbols = text.as_bytes();
    if symbols.len() % 4 == 1 {
        return Err(DecodeError);
    }
    let mut bytes = Vec::with_capacity(symbols.len() / 4 * 3 + 2);
    for chunk in symbols.chunks(4) {
        let mut group = 0;
        for (index, symbol) in chunk.iter().enumerate() {
            group |= sextet(*symbol)? << (18 - 6 * index);
        }
        let decoded = group.to_be_bytes();
        let length = chunk.len() - 1;
        if (length == 1 && group & 0xffff != 0) || (length == 2 && group & 0xff != 0) {
            return Err(DecodeError);
        }
        bytes.extend(decoded.iter().skip(1).take(length));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test vectors of RFC 4648, section 10, without their padding.
    const VECTORS: [(&str, &str); 7] = [
        ("", ""),
        ("f", "Zg"),
        ("fo", "Zm8"),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg"),
        ("fooba", "Zm9vYmE"),
        ("foobar", "Zm9vYmFy"),
    ];

    #[test]
    fn idn_3_2_rfc_4648_vectors_encode_and_decode() {
        for (bytes, text) in VECTORS {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
    }

    #[test]
    fn idn_3_2_the_url_alphabet_is_used() {
        assert_eq!(encode(&[0xfb, 0xff]), "-_8");
        assert_eq!(decode("-_8").unwrap(), [0xfb, 0xff]);
    }

    #[test]
    fn idn_3_2_padding_foreign_symbols_and_bad_lengths_are_rejected() {
        for text in ["Zg==", "Zm8=", "Z", "Zm9vY", "Zm+v", "Zm/v", "Zm 9v"] {
            assert_eq!(decode(text), Err(DecodeError), "{text}");
        }
    }

    #[test]
    fn idn_3_2_non_zero_unused_bits_are_rejected() {
        assert_eq!(decode("Zh"), Err(DecodeError));
        assert_eq!(decode("Zm9"), Err(DecodeError));
    }
}
