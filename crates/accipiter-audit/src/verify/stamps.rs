//! The report of the time stamps of the verified seals (AUD-7.8, AUD-8.3a): every stored time
//! stamp of a declared service is checked as AUD-7.7 states, without the clock condition and
//! without the nonce, which only the exchange knew; each declared service without a time stamp
//! of a seal is listed as missing. Neither changes the answer.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use aws_lc_rs::digest::{SHA256, digest};

use accipiter_ports::{ObjectStore, StoreError, TimestampEntry, TimestampReport};

use super::seals::StoredSeal;
use crate::seal::{seals_prefix, timestamp_of};
use crate::timestamp::{DeclaredService, Expected, check};

/// The stored time stamps of the seals place, by seal number and service name.
pub(super) async fn stored_stamps<S: ObjectStore + ?Sized>(
    seals: &S,
) -> Result<BTreeMap<(u64, String), Vec<u8>>, StoreError> {
    let prefix = seals_prefix().map_err(|_| StoreError::Unavailable)?;
    let mut found = BTreeMap::new();
    for entry in seals.list(Some(&prefix)).await? {
        let Some((number, service)) = timestamp_of(&entry.key) else {
            continue;
        };
        let stored = seals
            .read(&entry.key)
            .await?
            .ok_or(StoreError::Unavailable)?;
        found.insert((NonZeroU64::get(number), service.to_owned()), stored.bytes);
    }
    Ok(found)
}

/// The report of the time stamps of `selected` by `services`, from `stamps`.
pub(super) fn report(
    selected: &[StoredSeal],
    services: &[DeclaredService],
    stamps: &BTreeMap<(u64, String), Vec<u8>>,
) -> TimestampReport {
    let mut report = TimestampReport::default();
    for seal in selected {
        let hash = digest(&SHA256, &seal.bytes);
        let expected = Expected {
            seal_hash: hash.as_ref(),
            nonce: None,
            now_seconds: None,
        };
        for service in services {
            let name = service.name.as_str();
            let entry = TimestampEntry {
                seal_seq: seal.number,
                service: name.to_owned(),
            };
            match stamps.get(&(seal.number, name.to_owned())) {
                None => report.missing.push(entry),
                Some(bytes) if check(bytes, &service.certificate, &expected).is_err() => {
                    report.invalid.push(entry);
                }
                Some(_) => {}
            }
        }
    }
    report.invalid.sort();
    report.missing.sort();
    report
}
