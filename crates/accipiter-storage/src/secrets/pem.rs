//! The PEM encoding of a private key (RFC 7468, section 10, and the `RSA PRIVATE KEY` and
//! `EC PRIVATE KEY` labels of PKCS#1 and SEC1) and of a certificate (RFC 7468, section 5).
//! Written here as a format, not a primitive (TEC-2.2).

use super::base64::{Encoding, decode};

/// The label of a PKCS#8 private key.
const PKCS8: &str = "PRIVATE KEY";

/// The labels of a private key a door's TLS accepts: PKCS#8, PKCS#1 and SEC1 (OPS-4.1a).
const TLS_LABELS: [&str; 3] = [PKCS8, "RSA PRIVATE KEY", "EC PRIVATE KEY"];

/// The DER bytes of the one `PRIVATE KEY` block that `text` is, or `None` otherwise.
pub(super) fn private_key(text: &str) -> Option<Vec<u8>> {
    block(text, PKCS8)
}

/// The DER bytes of the one block labelled `PRIVATE KEY`, `RSA PRIVATE KEY` or
/// `EC PRIVATE KEY` that `text` is, or `None` otherwise.
pub(super) fn tls_private_key(text: &str) -> Option<Vec<u8>> {
    TLS_LABELS.iter().find_map(|label| block(text, label))
}

/// The DER bytes of the one `CERTIFICATE` block that `text` is, or `None` otherwise.
pub(super) fn certificate(text: &str) -> Option<Vec<u8>> {
    block(text, "CERTIFICATE")
}

/// The DER bytes of the one block labelled `label` that `text` is, or `None` otherwise.
///
/// Lines end with `\n` or `\r\n`. Nothing may come before the first line or after the last; the
/// lines between are the standard base64 of the key, padded.
fn block(text: &str, label: &str) -> Option<Vec<u8>> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let (first, rest) = lines.split_first()?;
    let (last, body) = rest.split_last()?;
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    if *first != begin || *last != end || body.is_empty() || body.iter().any(|l| l.is_empty()) {
        return None;
    }
    decode(&body.concat(), Encoding::StandardPadded)
}

#[cfg(test)]
mod tests {
    use super::{certificate, private_key, tls_private_key};

    #[test]
    fn aud_7_7_a_certificate_is_one_certificate_block() {
        let text = "-----BEGIN CERTIFICATE-----\nZm9vYmFy\n-----END CERTIFICATE-----";
        assert_eq!(certificate(text).unwrap(), b"foobar");
        assert!(
            certificate("-----BEGIN PRIVATE KEY-----\nZm9vYmFy\n-----END PRIVATE KEY-----")
                .is_none()
        );
    }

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

    #[test]
    fn ops_4_1a_a_tls_key_is_one_block_of_three_labels() {
        for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
            let text = format!("-----BEGIN {label}-----\nZm9vYmFy\n-----END {label}-----");
            assert_eq!(tls_private_key(&text).unwrap(), b"foobar");
        }
        let text = "-----BEGIN RSA PRIVATE KEY-----\nZm9vYmFy\n-----END EC PRIVATE KEY-----";
        assert!(tls_private_key(text).is_none());
        let text = "-----BEGIN RSA PRIVATE KEY-----\nZm9vYmFy\n-----END RSA PRIVATE KEY-----";
        assert!(private_key(text).is_none());
    }
}
