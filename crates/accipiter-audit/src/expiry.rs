//! The expiry of the audit log (AUD-9.2 to AUD-9.9): whole UTC days, removed one at a time in
//! ascending order, each claimed by one replica.
//!
//! Day `D` expires when `D` plus `audit.retention_days` is before the current UTC day of the
//! injected clock. At start and then every hour, [`Expiry`] works on every expired day that
//! still has a period key or a group: it claims the day (AUD-9.8), verifies the records it is about
//! to delete (AUD-9.9a), writes one signed summary per chain (AUD-9.3a), deletes its groups and its
//! period key (steps 1 to 4 of AUD-9.9), and once the days are done
//! writes one `system` record `audit_expired` naming them (step 5) and finishes their claims. A
//! failure stops the work; the next check resumes it, and every step can run again without harm.
//! A chain that does not verify is left whole and raises `audit_integrity_broken`; the other
//! chains of its day go on, and the day stays unfinished until that chain verifies.
//! Before the groups of a day are deleted, the kept receipts of its `request` start records are
//! (RCP-5.1a). Seals and every other object of the durable place, active models included
//! (AUD-9.4, AUD-9.6), are never deleted: only groups under `audit/`, period keys and kept
//! receipts are.
//!
//! Deletes go only through the [`DurableExpiryStore`], the durable place opened with the
//! credential of `[storage.durable_expiry]` (OPS-2.2).

mod check;
mod claim;
mod seals;
mod work;

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, AuditWait, Clock, DurableExpiryStore, ObjectStore,
    StoreError, UtcDay, UtcTimestamp, Version,
};

use crate::monitor::AuditMonitor;
use crate::seal::{SealKey, SealKeySet, publish_seal_key};
use crate::stored;
use claim::Claim;
pub(crate) use claim::{PREFIX as CLAIMS, is_claim};
use work::DayWork;

/// How often the expired days are checked (AUD-9.7).
pub const EXPIRY_INTERVAL: Duration = Duration::from_hours(1);
/// How long an expired day may wait before the alarm `audit_expiry_failed` (AUD-9.9)
/// **[Default]**.
const ALARM_AFTER: Duration = Duration::from_hours(24);

/// What one check of the expired days did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiryRound {
    /// The days removed, in ascending order.
    pub removed: Vec<UtcDay>,
}

/// What the expiry verifies and signs with.
#[derive(Debug)]
pub struct ExpirySeals<S> {
    /// The seals place: the seals of the records to delete, and the public seal keys the expiry
    /// trusts (AUD-8.3b, AUD-9.9a).
    pub place: S,
    /// The seal signing key of the replica, which signs its summaries (AUD-9.3a).
    pub key: SealKey,
}

impl<S: ObjectStore> ExpirySeals<S> {
    /// The public seal keys of the place. The key of this replica is written there first when it
    /// is missing, because its start could not write it (AUD-8.3b): a summary signed with a key
    /// that is not there would not be valid.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place fails, or when the key cannot be read back from
    /// it: nothing may be deleted under a summary that nobody can verify (AUD-9.3a).
    async fn trusted(&self) -> Result<SealKeySet, StoreError> {
        let keys = SealKeySet::from_place(&self.place).await?;
        if keys.contains(self.key.kid()) {
            return Ok(keys);
        }
        publish_seal_key(&self.place, &self.key).await?;
        let keys = SealKeySet::from_place(&self.place).await?;
        if !keys.contains(self.key.kid()) {
            return Err(StoreError::Unavailable);
        }
        Ok(keys)
    }
}

/// The expiry task of one replica.
pub struct Expiry<E, S, C> {
    store: E,
    seals: ExpirySeals<S>,
    clock: C,
    trail: Arc<dyn AuditTrail>,
    chain_id: String,
    retention_days: NonZeroU32,
    monitor: Arc<dyn AuditMonitor>,
    alarmed: AtomicBool,
}

impl<E: DurableExpiryStore, S: ObjectStore, C: Clock> Expiry<E, S, C> {
    /// The expiry of the replica whose chain is `chain_id` and whose audit log is `trail`,
    /// deleting through `store` what it verifies and signs with `seals`, keeping records
    /// `retention_days` (AUD-9.1), on the instants of `clock`, reporting its alarms to `monitor`.
    pub fn new(
        store: E,
        seals: ExpirySeals<S>,
        clock: C,
        trail: Arc<dyn AuditTrail>,
        chain_id: String,
        retention_days: NonZeroU32,
        monitor: Arc<dyn AuditMonitor>,
    ) -> Self {
        Self {
            store,
            seals,
            clock,
            trail,
            chain_id,
            retention_days,
            monitor,
            alarmed: AtomicBool::new(false),
        }
    }

    /// Checks now, then every [`EXPIRY_INTERVAL`] waited through `wait`, for as long as it runs
    /// (AUD-9.7). A failed check is retried at the next one.
    pub async fn keep_running<W: AuditWait + ?Sized>(&self, wait: &W) {
        loop {
            let _ = self.check().await;
            wait.wait(EXPIRY_INTERVAL).await;
        }
    }

    /// One check: removes every expired day it can, in ascending order (AUD-9.7 to AUD-9.9a),
    /// raising `audit_integrity_broken` once when a chain of one does not verify, then raises or
    /// closes the alarm `audit_expiry_failed`.
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when a step fails; the work stops there.
    pub async fn check(&self) -> Result<ExpiryRound, AuditError> {
        let now = self.clock.now_utc();
        let outcome = self.remove_expired(now).await;
        self.report(now).await;
        outcome.map_err(|_| AuditError::Unavailable)
    }

    /// The last expired day: `D` expires when `D` plus the retention is before today.
    fn last_expired(&self, now: UtcTimestamp) -> UtcDay {
        UtcDay::of(now).plus(-1 - i64::from(self.retention_days.get()))
    }

    /// The expired days that still have a period key or a group, or whose work started and did
    /// not end, ascending.
    async fn expired_days(&self, now: UtcTimestamp) -> Result<BTreeSet<UtcDay>, StoreError> {
        let last = self.last_expired(now);
        let chains = stored::chains(&self.store).await?;
        let mut days = work::key_days(&self.store).await?;
        days.extend(claim::unfinished(&self.store).await?);
        days.extend(
            chains
                .iter()
                .flat_map(|chain| chain.groups.iter().filter_map(work::group_day)),
        );
        Ok(days.into_iter().filter(|day| *day <= last).collect())
    }

    async fn remove_expired(&self, now: UtcTimestamp) -> Result<ExpiryRound, StoreError> {
        let mut held: Vec<(UtcDay, Version)> = Vec::new();
        let days = self.expired_days(now).await?;
        if days.is_empty() {
            return Ok(ExpiryRound { removed: vec![] });
        }
        let mut broken = false;
        for day in days {
            match claim::claim(&self.store, day, &self.chain_id, now).await? {
                Claim::Held(version) => {
                    match work::remove_day(&self.store, &self.seals, day).await? {
                        DayWork::Ended => held.push((day, version)),
                        DayWork::Broken => {
                            if !std::mem::replace(&mut broken, true) {
                                self.monitor.integrity_broken();
                            }
                        }
                    }
                }
                Claim::Done => {}
                Claim::Busy => break,
            }
        }
        let removed: Vec<UtcDay> = held.iter().map(|(day, _)| *day).collect();
        if !removed.is_empty() {
            let periods = removed.iter().map(|day| day.text()).collect();
            self.trail
                .record(&AuditEvent::AuditExpired { periods })
                .await
                .map_err(|_| StoreError::Unavailable)?;
        }
        for (day, version) in &held {
            claim::finish(&self.store, *day, &self.chain_id, now, version).await?;
        }
        Ok(ExpiryRound { removed })
    }

    /// Raises the alarm when a day has waited more than 24 hours since it expired and its work
    /// has not ended, and closes it once no such day is left (AUD-9.9). A day expires at the
    /// start of the day after its last day of retention.
    async fn report(&self, now: UtcTimestamp) {
        let late = self.late_day(now).await.unwrap_or(true);
        if late && !self.alarmed.swap(true, Ordering::AcqRel) {
            self.monitor.expiry_failed();
        }
        if !late && self.alarmed.swap(false, Ordering::AcqRel) {
            self.monitor.expiry_recovered();
        }
    }

    async fn late_day(&self, now: UtcTimestamp) -> Result<bool, StoreError> {
        let alarm_after = i128::try_from(ALARM_AFTER.as_nanos()).unwrap_or(i128::MAX);
        let retention = i64::from(self.retention_days.get());
        for day in self.expired_days(now).await? {
            let expired_at = day.plus(retention + 1).start();
            let waited = now.unix_nanoseconds() - expired_at.unix_nanoseconds();
            if waited > alarm_after && !claim::is_done(&self.store, day).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl<E, S, C> std::fmt::Debug for Expiry<E, S, C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Expiry")
            .field("chain_id", &self.chain_id)
            .finish_non_exhaustive()
    }
}
