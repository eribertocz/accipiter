//! The introspection request: the form of RFC 7662, section 2.1, authenticated with HTTP Basic
//! (`client_secret_basic`, IDN-9.5).

use std::fmt;

use crate::fetching::FormPost;

/// The standard alphabet of RFC 4648, table 1, used by HTTP Basic (RFC 7617).
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The upper-case hexadecimal digits of a percent-encoded byte.
const HEXADECIMAL: &[u8; 16] = b"0123456789ABCDEF";

/// The client secret of an introspection endpoint, read from the secrets store (OPS-4.1a). It
/// never appears in `Debug` (ENG-3.10).
#[derive(Clone, PartialEq, Eq)]
pub struct ClientSecret(String);

impl ClientSecret {
    /// The secret `value`.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Debug for ClientSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClientSecret")
            .finish_non_exhaustive()
    }
}

/// The value of the `Authorization` header of an issuer. It never appears in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BasicAuthorization(String);

impl BasicAuthorization {
    /// `Basic` and the base64 of `<client_id>:<secret>`, each encoded as a form value first
    /// (RFC 6749, section 2.3.1, which RFC 7662 uses).
    pub(crate) fn new(client_id: &str, secret: &ClientSecret) -> Self {
        let pair = format!("{}:{}", form_value(client_id), form_value(&secret.0));
        Self(format!("Basic {}", base64(pair.as_bytes())))
    }
}

impl fmt::Debug for BasicAuthorization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BasicAuthorization")
            .finish_non_exhaustive()
    }
}

/// The form of `token`: exactly `token` and `token_type_hint=access_token` (IDN-9.5).
pub(crate) fn form(authorization: &BasicAuthorization, token: &str) -> FormPost {
    let body = format!("token={}&token_type_hint=access_token", form_value(token));
    FormPost::new(authorization.0.clone(), body.into_bytes())
}

/// `text` encoded as a value of `application/x-www-form-urlencoded` (WHATWG URL, section 5.2):
/// ASCII letters, digits and `*-._` stay, a space becomes `+`, every other byte `%XX`.
fn form_value(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                encoded.push(char::from(byte));
            }
            b' ' => encoded.push('+'),
            _ => {
                encoded.push('%');
                for nibble in [byte >> 4, byte & 0x0f] {
                    encoded.extend(
                        HEXADECIMAL
                            .get(usize::from(nibble))
                            .map(|digit| char::from(*digit)),
                    );
                }
            }
        }
    }
    encoded
}

/// `bytes` in base64 with padding (RFC 4648, section 4).
fn base64(bytes: &[u8]) -> String {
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
        for (index, sextet) in sextets.iter().enumerate() {
            match ALPHABET.get(usize::from(*sextet)) {
                Some(symbol) if index <= chunk.len() => text.push(char::from(*symbol)),
                _ => text.push('='),
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_9_5_base64_follows_the_vectors_of_rfc_4648() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, output) in vectors {
            assert_eq!(base64(input.as_bytes()), output);
        }
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn idn_9_5_values_are_form_encoded() {
        assert_eq!(form_value("aZ09*-._"), "aZ09*-._");
        assert_eq!(form_value("a b+c/d:é"), "a+b%2Bc%2Fd%3A%C3%A9");
    }

    #[test]
    fn idn_9_5_the_authorization_is_basic_of_the_encoded_pair() {
        let secret = ClientSecret::new("s3cr:t".to_owned());
        let authorization = BasicAuthorization::new("accipiter", &secret);
        assert_eq!(
            authorization.0,
            format!("Basic {}", base64(b"accipiter:s3cr%3At"))
        );
        assert_eq!(format!("{secret:?}"), "ClientSecret { .. }");
        assert_eq!(format!("{authorization:?}"), "BasicAuthorization { .. }");
    }

    #[test]
    fn idn_9_5_the_form_has_exactly_the_token_and_its_hint() {
        let secret = ClientSecret::new("secret".to_owned());
        let authorization = BasicAuthorization::new("accipiter", &secret);
        let posted = form(&authorization, "a.b-c_d");
        assert_eq!(posted.body(), b"token=a.b-c_d&token_type_hint=access_token");
        assert_eq!(posted.authorization(), authorization.0);
        assert_eq!(format!("{posted:?}"), "FormPost { .. }");
    }
}
