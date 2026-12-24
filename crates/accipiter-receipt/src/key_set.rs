//! The history of the receipt keys and the JWKS document that publishes them (RCP-4.3, RCP-4.4).
//!
//! Each key a replica has read has one object in the durable place, `receipt-keys/<kid>.json`,
//! holding `kid`, `x` and `accipiter_signs_from`. It is written only if absent, at the start-up of
//! the replica, and never rewritten or removed: `accipiter_signs_until` of a key is derived
//! from the next newer key when the document is built (decision 0073). `accipiter_revoked_from`
//! comes from the revocations of the durable place, read again for every document (RCP-4.6a).

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ObjectForm, ObjectKey, ObjectStore};
use serde_json::{Map, Value};

use crate::error::ReceiptError;
use crate::jws::ALGORITHM;
use crate::key::thumbprint;
use crate::revocation::{REVOCATION_FOLDER, is_revocation, revocations};
use crate::time::is_utc_microseconds;

/// The folder of the history in the durable place.
pub(crate) const HISTORY_FOLDER: &str = "receipt-keys";

/// One key of the history: its `kid`, its `x` and the instant from which it could sign.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRecord {
    pub(crate) kid: String,
    pub(crate) x: String,
    pub(crate) signs_from: String,
}

impl KeyRecord {
    /// The key of the object of the key `kid`.
    pub(crate) fn object_key(kid: &str) -> Option<ObjectKey> {
        ObjectKey::new(&format!("{HISTORY_FOLDER}/{kid}.json"))
    }

    /// The object, in canonical JSON.
    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, ReceiptError> {
        let mut members = Map::new();
        members.insert("kid".to_owned(), Value::from(self.kid.as_str()));
        members.insert("x".to_owned(), Value::from(self.x.as_str()));
        members.insert(
            "accipiter_signs_from".to_owned(),
            Value::from(self.signs_from.as_str()),
        );
        canonical_json(&Value::Object(members))
            .map(String::into_bytes)
            .map_err(|_| ReceiptError::Internal)
    }

    /// The record stored at `key`, or `None` when the object is not a record of that key: its
    /// members are not exactly the three, its `kid` is not the thumbprint of its `x` or does not
    /// name its object, or its instant is not in the form this crate writes.
    fn parse(key: &ObjectKey, bytes: &[u8]) -> Option<Self> {
        let Value::Object(members) = serde_json::from_slice(bytes).ok()? else {
            return None;
        };
        let text = |name: &str| members.get(name)?.as_str().map(str::to_owned);
        let record = Self {
            kid: text("kid")?,
            x: text("x")?,
            signs_from: text("accipiter_signs_from")?,
        };
        let valid = members.len() == 3
            && record.kid == thumbprint(&record.x)
            && Self::object_key(&record.kid).as_ref() == Some(key)
            && is_utc_microseconds(&record.signs_from);
        valid.then_some(record)
    }

    /// The JWK of the key (RFC 8037), with the members of RCP-4.3.
    fn jwk(&self, signs_until: Option<&str>, revoked_from: Option<&String>) -> Value {
        let mut members = Map::new();
        members.insert("kty".to_owned(), Value::from("OKP"));
        members.insert("crv".to_owned(), Value::from("Ed25519"));
        members.insert("x".to_owned(), Value::from(self.x.as_str()));
        members.insert("use".to_owned(), Value::from("sig"));
        members.insert("alg".to_owned(), Value::from(ALGORITHM));
        members.insert("kid".to_owned(), Value::from(self.kid.as_str()));
        members.insert(
            "accipiter_signs_from".to_owned(),
            Value::from(self.signs_from.as_str()),
        );
        if let Some(until) = signs_until {
            members.insert("accipiter_signs_until".to_owned(), Value::from(until));
        }
        if let Some(from) = revoked_from {
            members.insert(
                "accipiter_revoked_from".to_owned(),
                Value::from(from.as_str()),
            );
        }
        Value::Object(members)
    }
}

/// The form of the object of the durable place at `key` with the content `bytes`: whether it is a
/// record of the history of the receipt keys or of their revocations (ADM-10.9).
#[must_use]
pub fn receipt_key_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    match key.as_str().split_once('/') {
        Some((HISTORY_FOLDER, _)) => ObjectForm::of(KeyRecord::parse(key, bytes).is_some()),
        Some((REVOCATION_FOLDER, _)) => ObjectForm::of(is_revocation(key, bytes)),
        _ => ObjectForm::Undefined,
    }
}

/// The JWKS document of the receipt keys (RCP-4.3), in canonical JSON: every key of the history
/// in `store`, newest first by `accipiter_signs_from`, each but the newest with the
/// `accipiter_signs_until` of the next newer key, and the `accipiter_revoked_from` of a revoked
/// key (RCP-4.6a). No key is ever left out (RCP-4.4).
///
/// # Errors
///
/// [`ReceiptError::Storage`] when the place cannot be listed or read, and
/// [`ReceiptError::Internal`] when an object of the history is not a record of its key.
pub async fn receipt_key_set<S: ObjectStore + ?Sized>(store: &S) -> Result<String, ReceiptError> {
    let folder = ObjectKey::new(HISTORY_FOLDER).ok_or(ReceiptError::Internal)?;
    let entries = store
        .list(Some(&folder))
        .await
        .map_err(ReceiptError::Storage)?;
    let mut records = Vec::with_capacity(entries.len());
    for entry in entries {
        let stored = store
            .read(&entry.key)
            .await
            .map_err(ReceiptError::Storage)?
            .ok_or(ReceiptError::Internal)?;
        records.push(KeyRecord::parse(&entry.key, &stored.bytes).ok_or(ReceiptError::Internal)?);
    }
    records.sort_by(|older, newer| {
        (&newer.signs_from, &newer.kid).cmp(&(&older.signs_from, &older.kid))
    });
    let revoked = revocations(store).await?;
    let keys = records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let newer = index.checked_sub(1).and_then(|newer| records.get(newer));
            let until = newer.map(|newer| newer.signs_from.as_str());
            record.jwk(until, revoked.get(&record.kid))
        })
        .collect();
    let mut document = Map::new();
    document.insert("keys".to_owned(), Value::Array(keys));
    canonical_json(&Value::Object(document)).map_err(|_| ReceiptError::Internal)
}
