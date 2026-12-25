//! The summaries of the deleted periods (AUD-9.3, AUD-9.3a): `audit-summaries/<chain_id>/<D>.json`
//! in the durable place, one for each chain and day the expiry removed, signed with the seal
//! signing key. This module alone writes, reads and checks them: verification and expiry use a
//! summary only when it reads whole, names the chain and the period of its key, and its signature
//! verifies with a public seal key they trust.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use accipiter_contracts::base64::{self, Encoding};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    AuditError, ConditionalWrite, Discrepancy, DiscrepancyKind, ObjectKey, ObjectStore, StoreError,
    UtcDay,
};

use crate::seal::{SealKey, SealKeySet, is_signed, signed};

/// The first segment of the keys of the summaries (AUD-9.9).
pub(crate) const PREFIX: &str = "audit-summaries";
/// The `contract` of every summary (AUD-9.3a).
const CONTRACT: &str = "accipiter.audit_summary";
/// How many members a summary has: those of AUD-9.3a and no other.
const MEMBERS: usize = 8;
/// The length of an Ed25519 signature.
const SIGNATURE_BYTES: usize = 64;

/// The records of one chain that one period took away (AUD-9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    /// The UTC day.
    pub(crate) period: UtcDay,
    /// The first sequence number deleted.
    pub(crate) first_seq: u64,
    /// The last sequence number deleted.
    pub(crate) last_seq: u64,
    /// The hash of the last record deleted.
    pub(crate) last_hash: String,
}

/// The valid summaries of a place, and the first object there that is not one.
#[derive(Debug, Default)]
pub(crate) struct Summaries {
    /// The latest valid summary of each chain, the one of its latest period, by `chain_id`
    /// (AUD-9.10).
    pub(crate) latest: BTreeMap<String, Summary>,
    /// The chains with an object that is not a valid summary.
    pub(crate) invalid: BTreeSet<String>,
    /// `summary_signature`, of the first object in the order of the keys that is not a valid
    /// summary (AUD-9.3a).
    pub(crate) discrepancy: Option<Discrepancy>,
}

/// The key of the summary of `chain_id` for `period` (AUD-9.9).
pub(crate) fn key(chain_id: &str, period: UtcDay) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{PREFIX}/{chain_id}/{}.json", period.text()))
}

/// The segment of `key` that names the chain, as it is written there.
pub(crate) fn chain_of(key: &ObjectKey) -> &str {
    key.as_str().split('/').nth(1).unwrap_or_default()
}

/// The chain and the period that `key` names, when it is the key of a summary.
fn named(key: &ObjectKey) -> Option<(&str, UtcDay)> {
    let rest = key.as_str().strip_prefix(PREFIX)?.strip_prefix('/')?;
    let (chain_id, name) = rest.split_once('/')?;
    Some((chain_id, UtcDay::parse(name.strip_suffix(".json")?)?))
}

/// The summary in `bytes` with its signed document, when they are the whole canonical form of
/// AUD-9.3a and name the chain and the period of `key`. Its signature is not verified here.
fn read(key: &ObjectKey, bytes: &[u8]) -> Option<(Summary, Map<String, Value>)> {
    let (chain_id, period) = named(key)?;
    let value: Value = serde_json::from_slice(bytes).ok()?;
    (canonical_json(&value).ok()?.as_bytes() == bytes).then_some(())?;
    let Value::Object(document) = value else {
        return None;
    };
    let text = |name: &str| document.get(name).and_then(Value::as_str);
    let signature = base64::decode(text("signature")?, Encoding::StandardPadded)?;
    let summary = Summary {
        period,
        first_seq: document.get("first_seq")?.as_u64()?,
        last_seq: document.get("last_seq")?.as_u64()?,
        last_hash: text("last_hash")?.to_owned(),
    };
    let whole = document.len() == MEMBERS
        && text("contract") == Some(CONTRACT)
        && text("chain_id") == Some(chain_id)
        && text("period") == Some(period.text().as_str())
        && text("kid").is_some()
        && signature.len() == SIGNATURE_BYTES
        && (1..=summary.last_seq).contains(&summary.first_seq);
    whole.then_some((summary, document))
}

/// Whether `bytes` have the form of the summary that `key` names (ADM-10.9).
pub(crate) fn is_stored(key: &ObjectKey, bytes: &[u8]) -> bool {
    read(key, bytes).is_some()
}

/// The valid summary in the content `bytes` of `key`, signed with a key of `keys` (AUD-9.3a).
///
/// # Errors
///
/// The discrepancy `summary_signature`, with the chain that `key` names and the `last_seq` of the
/// object, 0 when it cannot be read.
fn checked(key: &ObjectKey, bytes: &[u8], keys: &SealKeySet) -> Result<Summary, Discrepancy> {
    if let Some((summary, document)) = read(key, bytes)
        && is_signed(document, keys)
    {
        return Ok(summary);
    }
    let last_seq = serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| value.get("last_seq")?.as_u64());
    Err(Discrepancy::Record {
        kind: DiscrepancyKind::SummarySignature,
        chain_id: chain_of(key).to_owned(),
        seq: last_seq.unwrap_or_default(),
    })
}

/// The key of every object of the place of the summaries in `store`, in order.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed.
pub(crate) async fn listed<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<Vec<ObjectKey>, StoreError> {
    let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
    let entries = store.list(Some(&prefix)).await?;
    Ok(entries.into_iter().map(|entry| entry.key).collect())
}

/// Reads and checks the objects `objects` of the place of the summaries in `store`, with the keys
/// of `keys` (AUD-9.3a).
///
/// # Errors
///
/// [`StoreError::Unavailable`] when an object cannot be read, or is gone: none is ever deleted.
pub(crate) async fn read_all<S: ObjectStore + ?Sized>(
    store: &S,
    objects: impl IntoIterator<Item = &ObjectKey>,
    keys: &SealKeySet,
) -> Result<Summaries, StoreError> {
    let mut found = Summaries::default();
    for key in objects {
        let stored = store.read(key).await?.ok_or(StoreError::Unavailable)?;
        match checked(key, &stored.bytes, keys) {
            Ok(summary) => {
                let latest = found.latest.get(chain_of(key));
                if latest.is_none_or(|latest| latest.period < summary.period) {
                    found.latest.insert(chain_of(key).to_owned(), summary);
                }
            }
            Err(discrepancy) => {
                found.invalid.insert(chain_of(key).to_owned());
                found.discrepancy.get_or_insert(discrepancy);
            }
        }
    }
    Ok(found)
}

/// Writes `summary` of `chain_id` to `store`, signed with `key`, only if absent (AUD-9.9), and
/// gives the summary the place then holds: this one, or the one another replica wrote first, when
/// it is valid with `keys`; `None` when that one is not.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be written or read.
pub(crate) async fn write<S: ObjectStore + ?Sized>(
    store: &S,
    chain_id: &str,
    summary: Summary,
    key: &SealKey,
    keys: &SealKeySet,
) -> Result<Option<Summary>, StoreError> {
    let object = self::key(chain_id, summary.period).ok_or(StoreError::Unavailable)?;
    let bytes = bytes(chain_id, &summary, key).map_err(|_| StoreError::Unavailable)?;
    match store.create(&object, bytes).await? {
        ConditionalWrite::Written(_) => Ok(Some(summary)),
        ConditionalWrite::Rejected => {
            let stored = store.read(&object).await?.ok_or(StoreError::Unavailable)?;
            Ok(checked(&object, &stored.bytes, keys).ok())
        }
    }
}

/// The canonical bytes of `summary` of `chain_id`, signed with `key` (AUD-9.3a).
fn bytes(chain_id: &str, summary: &Summary, key: &SealKey) -> Result<Vec<u8>, AuditError> {
    let members = [
        ("contract", json!(CONTRACT)),
        ("chain_id", json!(chain_id)),
        ("period", json!(summary.period.text())),
        ("first_seq", json!(summary.first_seq)),
        ("last_seq", json!(summary.last_seq)),
        ("last_hash", json!(summary.last_hash)),
    ];
    let document = members
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    signed(document, key)
}
