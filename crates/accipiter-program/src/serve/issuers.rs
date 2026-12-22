//! The record of the changes of the trusted issuers at start-up (AUD-3.6).
//!
//! The issuers last recorded are kept in the durable place at `identity/issuers.json`
//! ([`file`]). At start-up a replica compares its issuers with them by their hash. On a
//! difference it first claims the change: it replaces the file "only if unchanged" (OPS-2.3)
//! with its issuers and `claimed_at`, without `chain_id` and `seq`. A replica whose claim is
//! rejected reads the file again; replicas that start together with the same issuers thus
//! write one record between them. The claimer then writes the one `system` record
//! `issuers_changed` and completes the file with the record's `chain_id` and `seq`.
//!
//! A start that finds a claim for its own hash waits for it while `claimed_at` is less than
//! [`CLAIM_PATIENCE`] old by its clock, and after that takes it over and writes the record
//! itself, so a change is never left without a record. A record that cannot be written stops
//! the start (AUD-1.2); its claim is then taken over by a later start. With no file, every
//! issuer is `added`. The clock and the waits come through their interfaces (ENG-4.2).

mod file;

use std::time::Duration;

use accipiter_identity::ComparedIssuers;
use accipiter_ports::{
    AuditEvent, AuditTrail, AuditWait, Clock, ConditionalWrite, ObjectForm, ObjectKey, ObjectStore,
    StoreError, UtcTimestamp, Version,
};

use file::IssuersFile;

/// Where the issuers last recorded are kept in the durable place (AUD-3.6).
const ISSUERS_FILE: &str = "identity/issuers.json";

/// The form of the object of the durable place at `key` with the content `bytes`: whether it is
/// the file of the issuers (ADM-10.9).
pub fn issuers_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    match key.as_str().split_once('/') {
        Some(("identity", _)) => {
            ObjectForm::of(key.as_str() == ISSUERS_FILE && IssuersFile::read(bytes).is_ok())
        }
        _ => ObjectForm::Undefined,
    }
}

/// How long a start waits for a claim of its own hash before it takes it over (AUD-3.6).
pub const CLAIM_PATIENCE: Duration = Duration::from_secs(60);

/// The change of the issuers could not be compared, claimed or recorded: the start stops
/// (AUD-1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IssuersNotRecorded;

impl From<StoreError> for IssuersNotRecorded {
    fn from(_: StoreError) -> Self {
        Self
    }
}

/// The clock that dates and ages a claim, and the waits for a claim of another replica.
#[derive(Clone, Copy)]
pub struct ClaimTime<'a> {
    /// The clock.
    pub clock: &'a dyn Clock,
    /// The waits.
    pub wait: &'a dyn AuditWait,
}

/// What a start does with the file it found.
enum Step {
    /// Its issuers are recorded: nothing to write.
    Done,
    /// Another replica claimed its issuers: wait this long, then read again.
    Wait(Duration),
    /// Claim the change, or take the claim over.
    Claim,
}

/// What a start does with `found`, for its issuers of hash `hash`, at `now`.
fn step(found: Option<&IssuersFile>, hash: &str, now: UtcTimestamp) -> Step {
    let Some(found) = found.filter(|found| found.hash() == hash) else {
        return Step::Claim;
    };
    let Some(claimed_at) = found.claimed_at() else {
        return Step::Done;
    };
    let nanoseconds = now.unix_nanoseconds() - claimed_at.unix_nanoseconds();
    let age = Duration::from_nanos(u64::try_from(nanoseconds).unwrap_or(0));
    CLAIM_PATIENCE
        .checked_sub(age)
        .filter(|left| !left.is_zero())
        .map_or(Step::Claim, Step::Wait)
}

/// Compares `declared` with the issuers last recorded in `store` and, on a difference, writes
/// one `system` record `issuers_changed` to `trail` (AUD-3.6). Nothing is written when another
/// replica recorded `declared`, or completes its claim within [`CLAIM_PATIENCE`].
///
/// # Errors
///
/// [`IssuersNotRecorded`] when the file cannot be read or written, does not hold what this
/// module writes, or the record is not confirmed (AUD-1.2).
pub async fn record_issuer_changes<S: ObjectStore>(
    store: &S,
    trail: &dyn AuditTrail,
    declared: &ComparedIssuers,
    time: ClaimTime<'_>,
) -> Result<(), IssuersNotRecorded> {
    let key = ObjectKey::new(ISSUERS_FILE).ok_or(IssuersNotRecorded)?;
    let hash = declared.hash();
    loop {
        let found = store.read(&key).await?;
        let file = found
            .as_ref()
            .map(|object| IssuersFile::read(&object.bytes));
        let file = file.transpose()?;
        let now = time.clock.now_utc();
        match step(file.as_ref(), &hash, now) {
            Step::Done => return Ok(()),
            Step::Wait(left) => {
                time.wait.wait(left).await;
                continue;
            }
            Step::Claim => {}
        }
        let previous = file.map_or_else(ComparedIssuers::default, IssuersFile::last_recorded);
        let claim = IssuersFile::claim(&hash, declared, &previous, now).bytes()?;
        let written = match &found {
            None => store.create(&key, claim).await?,
            Some(object) => store.update(&key, claim, &object.version).await?,
        };
        if let ConditionalWrite::Written(claimed) = written {
            let event = AuditEvent::IssuersChanged {
                changes: declared.changes(&previous),
            };
            let position = trail.record(&event).await.map_err(|_| IssuersNotRecorded)?;
            let done = IssuersFile::recorded(&hash, declared, &position.chain_id, position.seq);
            complete(store, &key, done.bytes()?, &claimed).await;
            return Ok(());
        }
    }
}

/// Completes the claim at `claimed` with `done`. The record is already written: a claim left
/// uncompleted is taken over by a later start, which records the change once more.
async fn complete<S: ObjectStore>(store: &S, key: &ObjectKey, done: Vec<u8>, claimed: &Version) {
    let _ = store.update(key, done, claimed).await;
}

#[cfg(test)]
mod tests;
