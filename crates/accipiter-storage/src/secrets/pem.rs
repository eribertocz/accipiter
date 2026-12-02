//! The PEM encoding of a PKCS#8 private key (RFC 7468, section 10). Written here as a format, not
//! a primitive (TEC-2.2).

use super::base64::{Encoding, decode};

const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const END: &str = "-----END PRIVATE KEY-----";

/// The DER bytes of the one `PRIVATE KEY` block that `text` is, or `None` otherwise.
///
/// Lines end with `\n` or `\r\n`. Nothing may come before the first line or after the last; the
/// lines between are the standard base64 of the key, padded.
pub(super) fn private_key(text: &str) -> Option<Vec<u8>> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let (first, rest) = lines.split_first()?;
    let (last, body) = rest.split_last()?;
    if *first != BEGIN || *last != END || body.is_empty() || body.iter().any(|l| l.is_empty()) {
        return None;
    }
    decode(&body.concat(), Encoding::StandardPadded)
}

#[cfg(test)]
mod tests {
    use super::private_key;

    #[test]
    fn ops_4_1a_one_block_decodes() {
        let text = "-----BEGIN PRIVATE KEY-----\nZm9v\nYmFy\n-----END PRIVATE KEY-----";
        assert_eq!(private_key(text).unwrap(), b"foobar");
        let text = "-----BEGIN PRIVATE KEY-----\r\nZm9vYmFy\r\n-----END PRIVATE KEY-----";
        assert_eq!(private_key(text).unwrap(), b"foobar");
    }

    #[test]
    fn ops_4_1a_anything_else_is_refused() {
        for text in [
            "",
            "Zm9vYmFy",
            "-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY-----",
            "-----BEGIN PUBLIC KEY-----\nZm9vYmFy\n-----END PUBLIC KEY-----",
            "x\n-----BEGIN PRIVATE KEY-----\nZm9vYmFy\n-----END PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY-----\nZm9vYmFy\n-----END PRIVATE KEY-----\n",
            "-----BEGIN PRIVATE KEY-----\nZm9v\n\nYmFy\n-----END PRIVATE KEY-----",
            "-----BEGIN PRIVATE KEY-----\nZm9vYmF\n-----END PRIVATE KEY-----",
        ] {
            assert!(private_key(text).is_none(), "{text:?}");
        }
    }
}
