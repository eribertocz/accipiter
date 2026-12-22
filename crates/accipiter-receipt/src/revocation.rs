//! The revocations of receipt keys in the durable place (RCP-4.6, RCP-4.6a).
//!
//! A revocation is the object `receipt-key-revocations/<kid>.json`, holding exactly `kid` and
//! `accipiter_revoked_from` in RFC 8785 canonical form. It is written only if absent and never
//! rewritten or removed: a revocation is never undone, and when the object already exists its
//! instant is the one that holds.

use std::collections::BTreeMap;

use accipiter_contracts::base64;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ConditionalWrite, ObjectKey, ObjectStore, UtcTimestamp};
use serde_json::{Map, Value};

use crate::error::ReceiptError;
use crate::time::{is_utc_microseconds, utc_microseconds};

/// The folder of the revocations in the durable place.
pub(crate) const REVOCATION_FOLDER: &str = "receipt-key-revocations";

/// The length of an RFC 7638 thumbprint with SHA-256 in base64url: 32 bytes, 43 symbols.
const THUMBPRINT_LENGTH: usize = 43;

/// Whether `kid` is the RFC 7638 thumbprint of a key in base64url, as RCP-4.3 forms every `kid`:
/// the 43 symbols of 32 bytes (RCP-4.6b).
#[must_use]
pub fn is_thumbprint(kid: &str) -> bool {
    kid.len() == THUMBPRINT_LENGTH && base64::decode_url(kid).is_some_and(|bytes| bytes.len() == 32)
}

/// The revocation of the key `kid` from an instant (RCP-4.6a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    kid: String,
    revoked_from: String,
}

impl Revocation {
    /// The revocation of the key `kid` from `from`, which is written in UTC with microseconds,
    /// truncated toward the past. `None` when `kid` is not a thumbprint (RCP-4.6b).
    #[must_use]
    pub fn new(kid: &str, from: UtcTimestamp) -> Option<Self> {
        is_thumbprint(kid).then(|| Self {
            kid: kid.to_owned(),
            revoked_from: utc_microseconds(from),
        })
    }

    /// The `kid` of the revoked key.
    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    fn object_key(kid: &str) -> Option<ObjectKey> {
        ObjectKey::new(&format!("{REVOCATION_FOLDER}/{kid}.json"))
    }

    fn to_bytes(&self) -> Result<Vec<u8>, ReceiptError> {
        let mut members = Map::new();
        members.insert("kid".to_owned(), Value::from(self.kid.as_str()));
        members.insert(
            "accipiter_revoked_from".to_owned(),
            Value::from(self.revoked_from.as_str()),
        );
        canonical_json(&Value::Object(members))
            .map(String::into_bytes)
            .map_err(|_| ReceiptError::Internal)
    }

    /// The revocation stored at `key`, or `None` when the object is not one: its members are not
    /// exactly the two, it does not name its object, or its instant is not in the written form.
    fn parse(key: &ObjectKey, bytes: &[u8]) -> Option<Self> {
        let Value::Object(members) = serde_json::from_slice(bytes).ok()? else {
            return None;
        };
        let text = |name: &str| members.get(name)?.as_str().map(str::to_owned);
        let revocation = Self {
            kid: text("kid")?,
            revoked_from: text("accipiter_revoked_from")?,
        };
        let valid = members.len() == 2
            && Self::object_key(&revocation.kid).as_ref() == Some(key)
            && is_utc_microseconds(&revocation.revoked_from);
        valid.then_some(revocation)
    }
}

/// Whether the object at `key` with the content `bytes` is a revocation (ADM-10.9).
pub(crate) fn is_revocation(key: &ObjectKey, bytes: &[u8]) -> bool {
    Revocation::parse(key, bytes).is_some()
}

/// Writes the object of each of `revocations` to `store`, only if absent (RCP-4.6a). An object
/// already there is kept as it is, with its own instant.
///
/// # Errors
///
/// [`ReceiptError::Storage`] when the place cannot be written.
pub async fn record_revocations<S: ObjectStore + ?Sized>(
    store: &S,
    revocations: &[Revocation],
) -> Result<(), ReceiptError> {
    for revocation in revocations {
        let key = Revocation::object_key(&revocation.kid).ok_or(ReceiptError::Internal)?;
        match store.create(&key, revocation.to_bytes()?).await {
            Ok(ConditionalWrite::Written(_) | ConditionalWrite::Rejected) => {}
            Err(error) => return Err(ReceiptError::Storage(error)),
        }
    }
    Ok(())
}

/// The `accipiter_revoked_from` of every revoked key of `store`, by `kid`.
///
/// # Errors
///
/// [`ReceiptError::Storage`] when the place cannot be listed or read, and
/// [`ReceiptError::Internal`] when an object of the folder is not a revocation.
pub(crate) async fn revocations<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<BTreeMap<String, String>, ReceiptError> {
    let folder = ObjectKey::new(REVOCATION_FOLDER).ok_or(ReceiptError::Internal)?;
    let entries = store
        .list(Some(&folder))
        .await
        .map_err(ReceiptError::Storage)?;
    let mut revoked = BTreeMap::new();
    for entry in entries {
        let stored = store
            .read(&entry.key)
            .await
            .map_err(ReceiptError::Storage)?
            .ok_or(ReceiptError::Internal)?;
        let revocation =
            Revocation::parse(&entry.key, &stored.bytes).ok_or(ReceiptError::Internal)?;
        revoked.insert(revocation.kid, revocation.revoked_from);
    }
    Ok(revoked)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KID: &str = "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k";

    #[test]
    fn rcp_4_6b_a_kid_is_the_base64url_of_32_bytes() {
        assert!(is_thumbprint(KID));
        for kid in [
            "PrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k",
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4l",
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4=",
        ] {
            assert!(!is_thumbprint(kid), "{kid}");
        }
    }

    #[test]
    fn rcp_4_6a_the_object_holds_exactly_the_kid_and_the_instant() {
        let from = UtcTimestamp::from_unix_nanoseconds(1_798_102_800_000_000_999);
        let revocation = Revocation::new(KID, from).unwrap();
        let bytes = revocation.to_bytes().unwrap();
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            format!(r#"{{"accipiter_revoked_from":"2026-12-24T09:00:00.000000Z","kid":"{KID}"}}"#)
        );
        let key = Revocation::object_key(KID).unwrap();
        assert_eq!(Revocation::parse(&key, &bytes), Some(revocation));
        let other = Revocation::object_key(&KID.replace('k', "j")).unwrap();
        assert_eq!(Revocation::parse(&other, &bytes), None);
        assert!(is_revocation(&key, &bytes) && !is_revocation(&other, &bytes));
        assert_eq!(Revocation::new("not-a-kid", from), None);
    }

    #[test]
    fn rcp_6_2a_decoding_reverses_encoding_and_refuses_any_other_text() {
        use accipiter_contracts::base64::{decode_url as decode, encode_url as encode};
        let is_text = base64::has_url_form;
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
}
