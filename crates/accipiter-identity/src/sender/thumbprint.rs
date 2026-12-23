//! The JWK thumbprint of RFC 7638, with SHA-256, as `cnf.jkt` carries it (RFC 9449, section 6).

use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

use accipiter_contracts::base64;

/// The base64url SHA-256 of the required members of `jwk`, in lexicographic order and without
/// whitespace (RFC 7638, section 3.2), or `None` for an unsupported key type or a required member
/// that is missing or not a string.
pub(super) fn of(jwk: &Map<String, Value>) -> Option<String> {
    let required: &[&str] = match jwk.get("kty")?.as_str()? {
        "EC" => &["crv", "kty", "x", "y"],
        "OKP" => &["crv", "kty", "x"],
        "RSA" => &["e", "kty", "n"],
        _ => return None,
    };
    let mut members = Vec::with_capacity(required.len());
    for name in required {
        let value = jwk.get(*name)?.as_str()?;
        let name = serde_json::to_string(name).ok()?;
        let value = serde_json::to_string(value).ok()?;
        members.push(format!("{name}:{value}"));
    }
    let canonical = format!("{{{}}}", members.join(","));
    Some(base64::encode_url(
        digest(&SHA256, canonical.as_bytes()).as_ref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn idn_10_3_thumbprint_of_rfc_7638_example() {
        let jwk = json!({
            "kty": "RSA",
            "n": "0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw",
            "e": "AQAB",
            "alg": "RS256",
            "kid": "2011-04-29"
        });
        assert_eq!(
            of(jwk.as_object().unwrap()).as_deref(),
            Some("NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs")
        );
    }

    #[test]
    fn idn_10_3_unsupported_or_incomplete_keys_have_no_thumbprint() {
        let symmetric = json!({"kty": "oct", "k": "AA"});
        assert_eq!(of(symmetric.as_object().unwrap()), None);
        let incomplete = json!({"kty": "EC", "crv": "P-256", "x": "AA"});
        assert_eq!(of(incomplete.as_object().unwrap()), None);
    }
}
