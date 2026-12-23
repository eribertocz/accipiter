//! A JWK set: the public keys of one issuer, by `kid`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::Value;

use super::PublicJwk;
use crate::algorithm::Algorithm;

/// The document is not a JWK set Accipiter can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySetError {
    /// The document is not a JSON object with a `keys` array of objects.
    Malformed,
    /// Two usable keys share a `kid`, so a token could not name one of them.
    RepeatedKeyId,
}

impl fmt::Display for KeySetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Malformed => "the key set is not a JWK set",
            Self::RepeatedKeyId => "two keys of the key set share a kid",
        })
    }
}

impl std::error::Error for KeySetError {}

/// The usable public signing keys of an issuer.
///
/// Members that are not usable signing keys are left out: no `kid`, a `use` other than `sig`,
/// symmetric or unsupported key types (IDN-4.5).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct KeySet {
    keys: BTreeMap<String, PublicJwk>,
}

impl KeySet {
    /// Reads a JWK set document (RFC 7517, section 5).
    ///
    /// # Errors
    ///
    /// [`KeySetError`] when it is not a JWK set, or when two usable keys share a `kid`.
    pub fn from_json(document: &[u8]) -> Result<Self, KeySetError> {
        Self::read(document, |_| true)
    }

    /// Reads a JWK set document and keeps only the keys whose type suits one of `algorithms`
    /// (IDN-4.5).
    ///
    /// # Errors
    ///
    /// [`KeySetError`] when it is not a JWK set, or when two kept keys share a `kid`.
    pub(crate) fn for_algorithms(
        document: &[u8],
        algorithms: &BTreeSet<Algorithm>,
    ) -> Result<Self, KeySetError> {
        Self::read(document, |key| {
            algorithms
                .iter()
                .any(|algorithm| key.material.suits(*algorithm))
        })
    }

    fn read(document: &[u8], keep: impl Fn(&PublicJwk) -> bool) -> Result<Self, KeySetError> {
        let value: Value = serde_json::from_slice(document).map_err(|_| KeySetError::Malformed)?;
        let members = value
            .get("keys")
            .and_then(Value::as_array)
            .ok_or(KeySetError::Malformed)?;
        let mut keys = BTreeMap::new();
        for member in members {
            let object = member.as_object().ok_or(KeySetError::Malformed)?;
            if let Some(key) = PublicJwk::from_members(object).filter(&keep)
                && keys.insert(key.key_id.clone(), key).is_some()
            {
                return Err(KeySetError::RepeatedKeyId);
            }
        }
        Ok(Self { keys })
    }

    /// The key with this `kid`, if any.
    pub(crate) fn find(&self, key_id: &str) -> Option<&PublicJwk> {
        self.keys.get(key_id)
    }

    /// How many usable keys the set holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether the set holds no usable key.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_3_5_a_key_set_is_read_by_kid() {
        let x = accipiter_contracts::base64::encode_url(&[9; 32]);
        let document = format!(
            r#"{{"keys":[{{"kty":"OKP","crv":"Ed25519","kid":"one","x":"{x}"}},{{"kty":"oct","kid":"one","k":"AA"}}]}}"#
        );
        let set = KeySet::from_json(document.as_bytes()).unwrap();
        assert_eq!(set.len(), 1);
        assert!(set.find("one").is_some());
        assert!(set.find("two").is_none());
    }

    #[test]
    fn idn_4_5_only_keys_of_a_type_the_algorithms_use_are_kept() {
        let x = accipiter_contracts::base64::encode_url(&[9; 32]);
        let document = format!(
            r#"{{"keys":[{{"kty":"OKP","crv":"Ed25519","kid":"one","x":"{x}"}},{{"kty":"RSA","kid":"one","n":"AQ","e":"AQ"}}]}}"#
        );
        let eddsa = BTreeSet::from([Algorithm::EdDsa]);
        let set = KeySet::for_algorithms(document.as_bytes(), &eddsa).unwrap();
        assert_eq!(set.len(), 1);
        let rsa = BTreeSet::from([Algorithm::Rs256]);
        let set = KeySet::for_algorithms(document.as_bytes(), &rsa).unwrap();
        assert!(matches!(
            set.find("one").map(|key| &key.material),
            Some(crate::keys::KeyMaterial::Rsa { .. })
        ));
        assert_eq!(
            KeySet::from_json(document.as_bytes()),
            Err(KeySetError::RepeatedKeyId)
        );
    }

    #[test]
    fn idn_3_5_malformed_sets_and_repeated_kids_are_refused() {
        let x = accipiter_contracts::base64::encode_url(&[9; 32]);
        let key = format!(r#"{{"kty":"OKP","crv":"Ed25519","kid":"one","x":"{x}"}}"#);
        let repeated = format!(r#"{{"keys":[{key},{key}]}}"#);
        assert_eq!(
            KeySet::from_json(repeated.as_bytes()),
            Err(KeySetError::RepeatedKeyId)
        );
        assert_eq!(KeySet::from_json(b"[]"), Err(KeySetError::Malformed));
        assert_eq!(
            KeySet::from_json(br#"{"keys":[1]}"#),
            Err(KeySetError::Malformed)
        );
    }
}
