//! The history of the ticket keys (SES-2.9): one object per key in the durable place,
//! `session-keys/<kid>.json`, the RFC 8785 canonical JSON of `kid`, `signs_from` and `x`.
//!
//! A replica writes its own key only if absent, before the first ticket it signs, and never
//! rewrites or deletes an object. An object that is not a valid record is ignored: no ticket
//! verifies with it, and reading the history does not fail because of it.

use std::collections::BTreeMap;

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ConditionalWrite, ObjectKey, ObjectStore, StoreError, UtcTimestamp};
use serde_json::{Map, Value};

use super::key::{TicketKey, public_key, thumbprint};
use super::{strict_json, time};

/// The folder of the history in the durable place.
pub(crate) const HISTORY_FOLDER: &str = "session-keys";

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// One key of the history: its `kid`, its public key and the first instant it signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRecord {
    kid: String,
    x: String,
    signs_from: UtcTimestamp,
    public: Vec<u8>,
}

impl KeyRecord {
    /// The record of `key`, which signs from `signs_from`, truncated to the microsecond as it
    /// is written.
    fn of(key: &TicketKey, signs_from: UtcTimestamp) -> Option<Self> {
        Some(Self {
            kid: key.kid().to_owned(),
            x: key.x().to_owned(),
            signs_from: time::parse(&signs_from.rfc3339_microseconds())?,
            public: public_key(key.x())?,
        })
    }

    /// The key of the object of the key `kid`.
    pub(crate) fn object_key(kid: &str) -> Option<ObjectKey> {
        ObjectKey::new(&format!("{HISTORY_FOLDER}/{kid}.json"))
    }

    /// The object, in canonical JSON.
    fn to_bytes(&self) -> Option<Vec<u8>> {
        let mut members = Map::new();
        members.insert("kid".to_owned(), Value::from(self.kid.as_str()));
        members.insert(
            "signs_from".to_owned(),
            Value::from(self.signs_from.rfc3339_microseconds()),
        );
        members.insert("x".to_owned(), Value::from(self.x.as_str()));
        canonical_json(&Value::Object(members))
            .ok()
            .map(String::into_bytes)
    }

    /// The record stored at `key`, or `None` when the object is not a valid record: not the
    /// canonical JSON of exactly the three members in their forms, a `kid` that is not the
    /// thumbprint of its `x`, or an object that is not named by its `kid`.
    fn parse(key: &ObjectKey, bytes: &[u8]) -> Option<Self> {
        let members = strict_json::object(bytes)?;
        let text = |name: &str| members.get(name)?.as_str().map(str::to_owned);
        let x = text("x")?;
        let record = Self {
            kid: text("kid")?,
            signs_from: time::parse(&text("signs_from")?)?,
            public: public_key(&x)?,
            x,
        };
        let valid = members.len() == 3
            && record.kid == thumbprint(&record.x)
            && Self::object_key(&record.kid).as_ref() == Some(key)
            && record.to_bytes().as_deref() == Some(bytes);
        valid.then_some(record)
    }

    /// The public key.
    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }
}

/// Whether the object at `key` with the content `bytes` is a record of the history.
pub(crate) fn is_key_record(key: &ObjectKey, bytes: &[u8]) -> bool {
    KeyRecord::parse(key, bytes).is_some()
}

/// The keys of the history this replica knows, by `kid`.
#[derive(Debug, Default)]
pub(crate) struct KeyHistory {
    records: BTreeMap<String, KeyRecord>,
}

impl KeyHistory {
    /// Adds `record`; a record already known is kept, since no object is ever rewritten.
    pub(crate) fn insert(&mut self, record: KeyRecord) {
        self.records.entry(record.kid.clone()).or_insert(record);
    }

    /// Adds the records of `records`, as [`Self::insert`].
    pub(crate) fn extend(&mut self, records: impl IntoIterator<Item = KeyRecord>) {
        for record in records {
            self.insert(record);
        }
    }

    /// The record of `kid`, whatever its window.
    pub(crate) fn get(&self, kid: &str) -> Option<&KeyRecord> {
        self.records.get(kid)
    }

    /// Whether the key `kid` of the history still verifies at `now`: until the `signs_from` of
    /// the next newer key plus twice `max_duration_seconds`, that instant excluded, and with no
    /// limit while there is no newer key (SES-2.9).
    pub(crate) fn in_window(
        &self,
        kid: &str,
        now: UtcTimestamp,
        max_duration_seconds: u32,
    ) -> bool {
        let Some(record) = self.records.get(kid) else {
            return false;
        };
        let order = |candidate: &KeyRecord| {
            (
                candidate.signs_from.unix_nanoseconds(),
                candidate.kid.clone(),
            )
        };
        let mine = order(record);
        let next_newer = self
            .records
            .values()
            .filter(|candidate| order(candidate) > mine)
            .map(|candidate| candidate.signs_from.unix_nanoseconds())
            .min();
        next_newer.is_none_or(|signs_until| {
            let end = signs_until + 2 * i128::from(max_duration_seconds) * NANOSECONDS_PER_SECOND;
            now.unix_nanoseconds() < end
        })
    }
}

/// Every valid record under `session-keys/`. Objects that are not valid records, or that can
/// no longer be read after the listing, are left out.
///
/// # Errors
///
/// The failure of the listing.
pub(crate) async fn read_history<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<Vec<KeyRecord>, StoreError> {
    let folder = ObjectKey::new(HISTORY_FOLDER).ok_or(StoreError::Unavailable)?;
    let mut records = Vec::new();
    for entry in store.list(Some(&folder)).await? {
        if let Ok(Some(stored)) = store.read(&entry.key).await {
            records.extend(KeyRecord::parse(&entry.key, &stored.bytes));
        }
    }
    Ok(records)
}

/// The record of `kid`, read once from its object: `None` when there is no object or it is not
/// a valid record (SES-2.9).
///
/// # Errors
///
/// The failure of the read.
pub(crate) async fn read_record<S: ObjectStore + ?Sized>(
    store: &S,
    kid: &str,
) -> Result<Option<KeyRecord>, StoreError> {
    let Some(key) = KeyRecord::object_key(kid) else {
        return Ok(None);
    };
    Ok(store
        .read(&key)
        .await?
        .and_then(|stored| KeyRecord::parse(&key, &stored.bytes)))
}

/// Writes the record of `key`, signing from `now`, only if absent (OPS-2.3), and returns the
/// record in force: the one written, or the existing one when it is a valid record of `key`.
///
/// # Errors
///
/// The failure of the write, or of the read of an existing object.
pub(crate) async fn publish<S: ObjectStore + ?Sized>(
    store: &S,
    key: &TicketKey,
    now: UtcTimestamp,
) -> Result<KeyRecord, StoreError> {
    let record = KeyRecord::of(key, now).ok_or(StoreError::Unavailable)?;
    let object = KeyRecord::object_key(key.kid()).ok_or(StoreError::Unavailable)?;
    let bytes = record.to_bytes().ok_or(StoreError::Unavailable)?;
    match store.create(&object, bytes).await? {
        ConditionalWrite::Written(_) => Ok(record),
        ConditionalWrite::Rejected => Ok(read_record(store, key.kid())
            .await?
            .filter(|existing| existing.x == record.x)
            .unwrap_or(record)),
    }
}
