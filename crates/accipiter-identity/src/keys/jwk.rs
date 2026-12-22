//! One public key of a JWK set (RFC 7517, RFC 7518 section 6, RFC 8037).

use serde_json::{Map, Value};

use crate::algorithm::Algorithm;
use accipiter_contracts::base64;

/// Bytes of a P-256 coordinate.
const P256_COORDINATE_LENGTH: usize = 32;

/// Bytes of an Ed25519 public key.
const ED25519_KEY_LENGTH: usize = 32;

/// The public material of a key, by key type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyMaterial {
    /// `kty = RSA`: modulus and exponent, big-endian.
    Rsa { modulus: Vec<u8>, exponent: Vec<u8> },
    /// `kty = EC`, `crv = P-256`: the uncompressed point `04 || x || y`.
    P256 { point: Vec<u8> },
    /// `kty = OKP`, `crv = Ed25519`: the public key.
    Ed25519 { public_key: Vec<u8> },
}

/// A public signing key with its `kid`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PublicJwk {
    pub(crate) key_id: String,
    pub(crate) declared_algorithm: Option<String>,
    pub(crate) material: KeyMaterial,
}

fn text<'a>(members: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    members.get(name).and_then(Value::as_str)
}

fn bytes(members: &Map<String, Value>, name: &str) -> Option<Vec<u8>> {
    base64::decode_url(text(members, name)?)
}

fn sized(members: &Map<String, Value>, name: &str, length: usize) -> Option<Vec<u8>> {
    bytes(members, name).filter(|value| value.len() == length)
}

impl KeyMaterial {
    /// Reads the public material of a JWK, or `None` for an unsupported or symmetric key type,
    /// or malformed material.
    pub(crate) fn from_members(members: &Map<String, Value>) -> Option<Self> {
        match (text(members, "kty")?, text(members, "crv")) {
            ("RSA", _) => Some(Self::Rsa {
                modulus: bytes(members, "n").filter(|value| !value.is_empty())?,
                exponent: bytes(members, "e").filter(|value| !value.is_empty())?,
            }),
            ("EC", Some("P-256")) => {
                let mut point = vec![0x04];
                point.extend(sized(members, "x", P256_COORDINATE_LENGTH)?);
                point.extend(sized(members, "y", P256_COORDINATE_LENGTH)?);
                Some(Self::P256 { point })
            }
            ("OKP", Some("Ed25519")) => Some(Self::Ed25519 {
                public_key: sized(members, "x", ED25519_KEY_LENGTH)?,
            }),
            _ => None,
        }
    }

    /// Whether a key of this type can verify `algorithm` (IDN-4.5).
    pub(crate) const fn suits(&self, algorithm: Algorithm) -> bool {
        matches!(
            (self, algorithm),
            (Self::Rsa { .. }, Algorithm::Rs256 | Algorithm::Ps256)
                | (Self::P256 { .. }, Algorithm::Es256)
                | (Self::Ed25519 { .. }, Algorithm::EdDsa)
        )
    }
}

impl PublicJwk {
    /// Reads a public signing key, or `None` when the member is not one Accipiter can use: no
    /// `kid`, a `use` other than `sig` (IDN-4.5), an unsupported or symmetric key type, or
    /// malformed key material.
    pub(crate) fn from_members(members: &Map<String, Value>) -> Option<Self> {
        if members
            .get("use")
            .is_some_and(|usage| usage.as_str() != Some("sig"))
        {
            return None;
        }
        let declared_algorithm = match members.get("alg") {
            None => None,
            Some(value) => Some(value.as_str()?.to_owned()),
        };
        Some(Self {
            key_id: text(members, "kid")?.to_owned(),
            declared_algorithm,
            material: KeyMaterial::from_members(members)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn idn_4_5_a_key_type_suits_only_its_algorithms() {
        let rsa = KeyMaterial::Rsa {
            modulus: vec![1],
            exponent: vec![3],
        };
        let p256 = KeyMaterial::P256 { point: vec![4] };
        let ed25519 = KeyMaterial::Ed25519 {
            public_key: vec![5],
        };
        let suited = |material: &KeyMaterial| {
            Algorithm::DEFAULT
                .into_iter()
                .filter(|algorithm| material.suits(*algorithm))
                .collect::<Vec<_>>()
        };
        assert_eq!(suited(&rsa), [Algorithm::Rs256, Algorithm::Ps256]);
        assert_eq!(suited(&p256), [Algorithm::Es256]);
        assert_eq!(suited(&ed25519), [Algorithm::EdDsa]);
    }

    fn read(value: &Value) -> Option<PublicJwk> {
        PublicJwk::from_members(value.as_object()?)
    }

    #[test]
    fn idn_3_5_symmetric_and_unusable_keys_are_not_read() {
        let x = base64::encode_url(&[7; 32]);
        assert!(read(&json!({"kty": "OKP", "crv": "Ed25519", "kid": "a", "x": x})).is_some());
        assert!(read(&json!({"kty": "oct", "kid": "a", "k": "c2VjcmV0"})).is_none());
        assert!(read(&json!({"kty": "OKP", "crv": "Ed25519", "x": x})).is_none());
        assert!(
            read(&json!({"kty": "OKP", "crv": "Ed25519", "kid": "a", "use": "enc", "x": x}))
                .is_none()
        );
        assert!(read(&json!({"kty": "OKP", "crv": "Ed448", "kid": "a", "x": x})).is_none());
        assert!(read(&json!({"kty": "EC", "crv": "P-256", "kid": "a", "x": x})).is_none());
    }
}
