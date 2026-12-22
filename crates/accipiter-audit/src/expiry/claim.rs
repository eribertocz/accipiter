//! The claim of an expired day (AUD-9.8): `audit-expiry/<D>.json` in the durable place, written
//! "only if absent", holding `period`, the replica's `chain_id` and `time`, and `done: true` once
//! the work ended. A claim younger than one hour that names another replica is left alone; an
//! older one is taken over "only if unchanged".

use std::time::Duration;

use serde_json::{Map, Value, json};

use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    ConditionalWrite, ObjectKey, ObjectStore, StoreError, UtcDay, UtcTimestamp, Version,
    parse_instant,
};

/// The first segment of the keys of the claims.
pub(crate) const PREFIX: &str = "audit-expiry";
/// How long a claim of another replica is left alone (AUD-9.8) **[Default]**.
pub(super) const CLAIM_HOLD: Duration = Duration::from_hours(1);

/// What the claim of a day allows.
#[derive(Debug)]
pub(super) enum Claim {
    /// This replica holds the claim, at this version.
    Held(Version),
    /// Another replica holds a claim younger than [`CLAIM_HOLD`].
    Busy,
    /// The work of the day ended.
    Done,
}

/// The key of the claim of `day`.
fn key(day: UtcDay) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{}.json", day.text())).ok_or(StoreError::Unavailable)
}

/// The canonical bytes of the claim of `day` by `chain_id` at `now`, finished when `done`.
fn bytes(
    day: UtcDay,
    chain_id: &str,
    now: UtcTimestamp,
    done: bool,
) -> Result<Vec<u8>, StoreError> {
    let mut claim = Map::new();
    claim.insert("period".to_owned(), json!(day.text()));
    claim.insert("chain_id".to_owned(), json!(chain_id));
    claim.insert("time".to_owned(), json!(now.rfc3339_microseconds()));
    if done {
        claim.insert("done".to_owned(), json!(true));
    }
    canonical_json(&Value::Object(claim))
        .map(String::into_bytes)
        .map_err(|_| StoreError::Unavailable)
}

/// The days whose claim is not finished: work that started and has to resume (AUD-9.9).
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be listed or read.
pub(super) async fn unfinished<S: ObjectStore + ?Sized>(
    store: &S,
) -> Result<Vec<UtcDay>, StoreError> {
    let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
    let mut days = Vec::new();
    for entry in store.list(Some(&prefix)).await? {
        let name = entry
            .key
            .as_str()
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.strip_prefix('/'));
        let Some(day) = name.and_then(|name| UtcDay::parse(name.strip_suffix(".json")?)) else {
            continue;
        };
        let stored = store.read(&entry.key).await?;
        if stored.is_some_and(|stored| !finished(&stored.bytes)) {
            days.push(day);
        }
    }
    Ok(days)
}

/// Whether the work of `day` ended: its claim is finished.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be read.
pub(super) async fn is_done<S: ObjectStore + ?Sized>(
    store: &S,
    day: UtcDay,
) -> Result<bool, StoreError> {
    let stored = store.read(&key(day)?).await?;
    Ok(stored.is_some_and(|stored| finished(&stored.bytes)))
}

/// Whether `bytes` have the form of the claim of `day`.
pub(crate) fn is_claim(day: UtcDay, bytes: &[u8]) -> bool {
    let Ok(claim) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let text = |name: &str| claim.get(name).and_then(Value::as_str);
    text("period") == Some(day.text().as_str())
        && text("chain_id").is_some()
        && text("time").and_then(parse_instant).is_some()
}

fn finished(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|claim| claim.get("done").and_then(Value::as_bool))
        == Some(true)
}

/// Claims `day` for the replica `chain_id` at `now` (AUD-9.8).
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be read or written.
pub(super) async fn claim<S: ObjectStore + ?Sized>(
    store: &S,
    day: UtcDay,
    chain_id: &str,
    now: UtcTimestamp,
) -> Result<Claim, StoreError> {
    let key = key(day)?;
    if let ConditionalWrite::Written(version) = store
        .create(&key, bytes(day, chain_id, now, false)?)
        .await?
    {
        return Ok(Claim::Held(version));
    }
    let Some(stored) = store.read(&key).await? else {
        return Ok(Claim::Busy);
    };
    if finished(&stored.bytes) {
        return Ok(Claim::Done);
    }
    let claim: Value = serde_json::from_slice(&stored.bytes).unwrap_or(Value::Null);
    let own = claim.get("chain_id").and_then(Value::as_str) == Some(chain_id);
    let claimed_at = claim
        .get("time")
        .and_then(Value::as_str)
        .and_then(parse_instant);
    let hold = i128::try_from(CLAIM_HOLD.as_nanos()).unwrap_or(i128::MAX);
    let young = claimed_at.is_some_and(|at| now.unix_nanoseconds() - at.unix_nanoseconds() < hold);
    if young && !own {
        return Ok(Claim::Busy);
    }
    let fresh = bytes(day, chain_id, now, false)?;
    Ok(match store.update(&key, fresh, &stored.version).await? {
        ConditionalWrite::Written(version) => Claim::Held(version),
        ConditionalWrite::Rejected => Claim::Busy,
    })
}

/// Rewrites the claim of `day`, held at `version`, with `done: true` (AUD-9.8).
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be written or the claim changed.
pub(super) async fn finish<S: ObjectStore + ?Sized>(
    store: &S,
    day: UtcDay,
    chain_id: &str,
    now: UtcTimestamp,
    version: &Version,
) -> Result<(), StoreError> {
    match store
        .update(&key(day)?, bytes(day, chain_id, now, true)?, version)
        .await?
    {
        ConditionalWrite::Written(_) => Ok(()),
        ConditionalWrite::Rejected => Err(StoreError::Unavailable),
    }
}
