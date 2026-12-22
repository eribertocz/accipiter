//! The time stamps of a round (AUD-7.5, AUD-7.8): for each declared service, every seal of the
//! last 24 hours without its time stamp is stamped, its response checked as AUD-7.7 states and
//! stored beside the seal, in the seals place and in its copy.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use aws_lc_rs::digest::{SHA256, digest};
use serde_json::Value;

use accipiter_ports::{ObjectEntry, ObjectStore, Randomness, UtcTimestamp, parse_instant};

use crate::seal::{number_of, seal_key, timestamp_key, timestamp_of};
use crate::timestamp::{Expected, TimestampAuthority, check, request};

/// How far back a seal without a time stamp is asked for again (AUD-7.8).
pub(super) const RETRY_WINDOW_SECONDS: i128 = 24 * 60 * 60;

/// The nanoseconds of one second.
const NANOSECONDS: i128 = 1_000_000_000;

/// The seals and time stamps listed in the seals place.
pub(super) struct Listed {
    /// The seal numbers.
    pub(super) seals: BTreeSet<NonZeroU64>,
    /// The seal number and the service of each time stamp.
    pub(super) stamps: BTreeSet<(NonZeroU64, String)>,
}

impl Listed {
    /// The seals and time stamps of `entries`.
    pub(super) fn of(entries: &[ObjectEntry]) -> Self {
        Self {
            seals: entries
                .iter()
                .filter_map(|entry| number_of(&entry.key))
                .collect(),
            stamps: entries
                .iter()
                .filter_map(|entry| timestamp_of(&entry.key))
                .map(|(number, service)| (number, service.to_owned()))
                .collect(),
        }
    }
}

/// The seals whose `time` is within the window before `now`, newest first, reading the
/// `time` of each seal not in `times` from `seals` and keeping it there. Stops at the first
/// older seal: numbers grow with time.
///
/// # Errors
///
/// `Err(())` when a seal cannot be read.
pub(super) async fn recent<P: ObjectStore>(
    seals: &P,
    listed: &Listed,
    times: &mut BTreeMap<NonZeroU64, i128>,
    now: UtcTimestamp,
) -> Result<Vec<NonZeroU64>, ()> {
    let cutoff = now.unix_nanoseconds() - RETRY_WINDOW_SECONDS * NANOSECONDS;
    let mut found = Vec::new();
    for number in listed.seals.iter().rev() {
        let time = if let Some(time) = times.get(number) {
            *time
        } else {
            let time = seal_time(seals, *number).await?;
            times.insert(*number, time);
            time
        };
        if time < cutoff {
            times.retain(|kept, _| kept >= number);
            break;
        }
        found.push(*number);
    }
    Ok(found)
}

/// The `time` of the seal `number`, in nanoseconds since 1970-01-01 UTC.
async fn seal_time<P: ObjectStore>(seals: &P, number: NonZeroU64) -> Result<i128, ()> {
    let key = seal_key(number).map_err(|_| ())?;
    let stored = seals.read(&key).await.map_err(|_| ())?.ok_or(())?;
    let document: Value = serde_json::from_slice(&stored.bytes).map_err(|_| ())?;
    let time = document.get("time").and_then(Value::as_str).ok_or(())?;
    parse_instant(time)
        .map(UtcTimestamp::unix_nanoseconds)
        .ok_or(())
}

/// What one stamping needs besides the service.
pub(super) struct Stamping<'a, P, Q> {
    pub(super) seals: &'a P,
    pub(super) copy: Option<&'a Q>,
    pub(super) randomness: &'a dyn Randomness,
    pub(super) now: UtcTimestamp,
}

impl<P: ObjectStore, Q: ObjectStore> Stamping<'_, P, Q> {
    /// Asks `authority` for the time stamp of every seal of `recent` it lacks in `listed`.
    /// Answers whether every one was obtained, checked and stored.
    pub(super) async fn stamp_all(
        &self,
        authority: &TimestampAuthority,
        recent: &[NonZeroU64],
        listed: &Listed,
    ) -> bool {
        let name = authority.declared.name.as_str();
        let mut complete = true;
        for number in recent
            .iter()
            .rev()
            .filter(|number| !listed.stamps.contains(&(**number, name.to_owned())))
        {
            complete &= self.stamp(authority, *number).await;
        }
        complete
    }

    /// Asks `authority` for the time stamp of the seal `number`, checks it and stores it.
    async fn stamp(&self, authority: &TimestampAuthority, number: NonZeroU64) -> bool {
        let name = authority.declared.name.as_str();
        let outcome = self.obtain(authority, number).await;
        match outcome {
            Ok(response) => self.store(number, name, response).await,
            Err(cause) => {
                tracing::warn!(service = name, cause, "a seal was not time-stamped");
                false
            }
        }
    }

    /// The checked response of `authority` for the seal `number`, or the cause of its failure.
    async fn obtain(
        &self,
        authority: &TimestampAuthority,
        number: NonZeroU64,
    ) -> Result<Vec<u8>, &'static str> {
        let key = seal_key(number).map_err(|_| "seal_unreadable")?;
        let seal = match self.seals.read(&key).await {
            Ok(Some(stored)) => stored.bytes,
            _ => return Err("seal_unreadable"),
        };
        let hash = digest(&SHA256, &seal);
        let sent = request(hash.as_ref(), self.randomness).ok_or("request")?;
        let response = authority
            .exchange
            .exchange(&sent.bytes)
            .await
            .map_err(|_| "exchange")?;
        let seconds = self.now.unix_nanoseconds().div_euclid(NANOSECONDS);
        let expected = Expected {
            seal_hash: hash.as_ref(),
            nonce: Some(sent.nonce),
            now_seconds: u64::try_from(seconds).ok(),
        };
        check(&response, &authority.declared.certificate, &expected)
            .map_err(crate::timestamp::Refusal::name)?;
        Ok(response)
    }

    /// Stores `response` as the time stamp of the seal `number` by `service`, in the seals
    /// place, then in the copy; the copy of the round completes the copy if that write fails.
    async fn store(&self, number: NonZeroU64, service: &str, response: Vec<u8>) -> bool {
        let Ok(key) = timestamp_key(number, service) else {
            return false;
        };
        if self.seals.create(&key, response.clone()).await.is_err() {
            tracing::warn!(service, cause = "store", "a seal was not time-stamped");
            return false;
        }
        if let Some(copy) = self.copy {
            let _ = copy.create(&key, response).await;
        }
        true
    }
}
