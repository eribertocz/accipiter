//! Size and format of the token: a JWS in compact serialization (IDN-3.1, IDN-3.2).

use accipiter_contracts::base64;
use accipiter_ports::IdentityRejection;
use serde_json::{Map, Value};

/// The largest token, in bytes: 16 KiB (IDN-3.1).
pub(crate) const MAXIMUM_TOKEN_BYTES: usize = 16 * 1024;

/// A token split into its parts, not yet trusted.
pub(crate) struct ParsedToken<'a> {
    pub(crate) header: Map<String, Value>,
    pub(crate) algorithm: String,
    pub(crate) claims: Map<String, Value>,
    pub(crate) signing_input: &'a [u8],
    pub(crate) signature: Vec<u8>,
}

fn object(part: &str) -> Result<Map<String, Value>, IdentityRejection> {
    let bytes = base64::decode_url(part).ok_or(IdentityRejection::TokenMalformed)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(members)) => Ok(members),
        _ => Err(IdentityRejection::TokenMalformed),
    }
}

/// Checks the size, then splits and decodes the three parts.
///
/// The header MUST name its algorithm and MUST NOT carry `crit`: Accipiter understands no
/// extension (RFC 7515, section 4.1.11). The `jwk`, `jku`, `x5u` and `x5c` headers are never read
/// (IDN-3.5).
pub(crate) fn parse(token: &str) -> Result<ParsedToken<'_>, IdentityRejection> {
    if token.len() > MAXIMUM_TOKEN_BYTES {
        return Err(IdentityRejection::TokenTooLarge);
    }
    let mut parts = token.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(IdentityRejection::TokenMalformed);
    };
    let header_members = object(header)?;
    let claims = object(payload)?;
    let signature = base64::decode_url(signature).ok_or(IdentityRejection::TokenMalformed)?;
    if header_members.contains_key("crit") {
        return Err(IdentityRejection::TokenMalformed);
    }
    let algorithm = header_members
        .get("alg")
        .and_then(Value::as_str)
        .ok_or(IdentityRejection::TokenMalformed)?
        .to_owned();
    let signing_length = header.len() + 1 + payload.len();
    Ok(ParsedToken {
        header: header_members,
        algorithm,
        claims,
        signing_input: token
            .as_bytes()
            .get(..signing_length)
            .ok_or(IdentityRejection::TokenMalformed)?,
        signature,
    })
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::base64::{decode_url as decode, encode_url as encode};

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
            assert_eq!(decode(text), None, "{text}");
        }
    }

    #[test]
    fn idn_3_2_non_zero_unused_bits_are_rejected() {
        assert_eq!(decode("Zh"), None);
        assert_eq!(decode("Zm9"), None);
    }
}
