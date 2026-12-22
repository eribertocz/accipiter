//! The one base64 of the workspace, RFC 4648: the standard alphabet with padding (section 4)
//! and the URL alphabet without padding (section 5), the form of JWS and JWK (RFC 7515,
//! section 2). Written here as a format, not a primitive (TEC-2.2).
//!
//! Only the canonical text is read: no symbol outside the alphabet, no line break, padding only
//! where section 4 puts it, and the unused bits of the last symbol zero (section 3.5), so that
//! each byte string has exactly one text (audit of 2026-12-14, F-08).

/// The alphabet of RFC 4648, table 1, without its last two symbols, which differ by encoding.
const SHARED_ALPHABET: &[u8; 62] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// The two encodings of RFC 4648 that the workspace writes and reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Section 4: `+` and `/`, padded with `=` to a multiple of four symbols.
    StandardPadded,
    /// Section 5: `-` and `_`, without padding.
    UrlUnpadded,
}

impl Encoding {
    /// The symbol of the 6-bit `value`.
    fn symbol(self, value: u8) -> char {
        let symbol = match (value, self) {
            (62, Self::StandardPadded) => b'+',
            (63, Self::StandardPadded) => b'/',
            (62, Self::UrlUnpadded) => b'-',
            (63, Self::UrlUnpadded) => b'_',
            _ => SHARED_ALPHABET
                .get(usize::from(value))
                .copied()
                .unwrap_or(b'='),
        };
        char::from(symbol)
    }

    /// The 6-bit value of `symbol`, or `None` outside the alphabet.
    fn value(self, symbol: u8) -> Option<u8> {
        match (symbol, self) {
            (b'A'..=b'Z', _) => Some(symbol - b'A'),
            (b'a'..=b'z', _) => Some(symbol - b'a' + 26),
            (b'0'..=b'9', _) => Some(symbol - b'0' + 52),
            (b'+', Self::StandardPadded) | (b'-', Self::UrlUnpadded) => Some(62),
            (b'/', Self::StandardPadded) | (b'_', Self::UrlUnpadded) => Some(63),
            _ => None,
        }
    }
}

/// `bytes` in `encoding`.
#[must_use]
pub fn encode(bytes: &[u8], encoding: Encoding) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk.first().copied().unwrap_or(0);
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        let values = [
            first >> 2,
            ((first & 0x03) << 4) | (second >> 4),
            ((second & 0x0f) << 2) | (third >> 6),
            third & 0x3f,
        ];
        for (position, value) in values.into_iter().enumerate() {
            if position <= chunk.len() {
                text.push(encoding.symbol(value));
            } else if encoding == Encoding::StandardPadded {
                text.push('=');
            }
        }
    }
    text
}

/// The bytes that `text` encodes in `encoding`, or `None` when `text` is not their canonical
/// text in that encoding.
#[must_use]
pub fn decode(text: &str, encoding: Encoding) -> Option<Vec<u8>> {
    let symbols = unpadded(text.as_bytes(), encoding)?;
    if symbols.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(symbols.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &symbol in symbols {
        buffer = (buffer << 6) | u32::from(encoding.value(symbol)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits).to_le_bytes()[0]);
            buffer &= (1 << bits) - 1;
        }
    }
    (buffer == 0).then_some(bytes)
}

/// `bytes` in base64url without padding: [`encode`] with [`Encoding::UrlUnpadded`].
#[must_use]
pub fn encode_url(bytes: &[u8]) -> String {
    encode(bytes, Encoding::UrlUnpadded)
}

/// The bytes of `text` in base64url without padding: [`decode`] with [`Encoding::UrlUnpadded`].
#[must_use]
pub fn decode_url(text: &str) -> Option<Vec<u8>> {
    decode(text, Encoding::UrlUnpadded)
}

/// Whether `text` has the form of base64url without padding: symbols of the URL alphabet only,
/// and a length some bytes encode to (never one symbol more than a multiple of four), whether or
/// not the unused bits of its last symbol are zero.
#[must_use]
pub fn has_url_form(text: &str) -> bool {
    text.len() % 4 != 1
        && text
            .bytes()
            .all(|symbol| Encoding::UrlUnpadded.value(symbol).is_some())
}

/// The symbols of `text` without its padding, or `None` when the padding is wrong.
fn unpadded(text: &[u8], encoding: Encoding) -> Option<&[u8]> {
    match encoding {
        Encoding::UrlUnpadded => Some(text),
        Encoding::StandardPadded => {
            if !text.len().is_multiple_of(4) {
                return None;
            }
            let padding = text
                .iter()
                .rev()
                .take_while(|&&symbol| symbol == b'=')
                .count();
            text.get(..text.len() - padding).filter(|_| padding <= 2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Encoding, decode, decode_url, encode, encode_url, has_url_form};

    /// The test vectors of RFC 4648, section 10: bytes, padded text, unpadded text.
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
    fn eng_4_1_the_vectors_of_rfc_4648_encode_and_decode() {
        for (plain, padded, unpadded) in VECTORS {
            let plain = plain.as_bytes();
            assert_eq!(encode(plain, Encoding::StandardPadded), padded);
            assert_eq!(encode_url(plain), unpadded);
            assert_eq!(decode(padded, Encoding::StandardPadded).unwrap(), plain);
            assert_eq!(decode_url(unpadded).unwrap(), plain);
        }
    }

    #[test]
    fn eng_4_1_the_two_alphabets_are_apart() {
        assert_eq!(encode(&[0xfb, 0xff], Encoding::StandardPadded), "+/8=");
        assert_eq!(encode_url(&[0xfb, 0xff]), "-_8");
        assert_eq!(
            decode("+/8=", Encoding::StandardPadded).unwrap(),
            [0xfb, 0xff]
        );
        assert_eq!(decode_url("-_8").unwrap(), [0xfb, 0xff]);
        assert_eq!(decode_url("+/8"), None);
        assert_eq!(decode("-_8=", Encoding::StandardPadded), None);
    }

    #[test]
    fn eng_4_1_padding_out_of_place_and_stray_bits_are_refused() {
        for text in [
            "Zh", "Zm9", "Z", "Zg=", "Zg==", "Zm9vY", "Zm+v", "Zm/v", "Zm9 v", "Zm9v\n",
        ] {
            assert_eq!(decode_url(text), None, "{text:?}");
        }
        assert!(has_url_form("Zh"));
        for text in ["Zm9vY", "Zm9v=", "Zm+v", "Zm 9"] {
            assert!(!has_url_form(text), "{text:?}");
        }
        for text in [
            "Zh==", "Zg", "Zg=", "Z===", "====", "Zm=v", "Zm9vYg=a", "Zg==Zg==", "Zm9v-_8=",
            "Zm9 v", "Zm9v\n",
        ] {
            assert_eq!(decode(text, Encoding::StandardPadded), None, "{text:?}");
        }
    }
}
