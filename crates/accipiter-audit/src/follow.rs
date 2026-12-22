//! What follows each stored seal, apart from sealing so that it never delays a seal (OPS-2.12,
//! AUD-7.5, AUD-7.8): the time stamps of the declared services and the copy of the seals.
//!
//! After each seal it stores, the [`crate::Sealer`] wakes the [`SealFollower`] through its
//! [`SealNotice`]. A round lists the seals place once. For each service of
//! `[[audit.timestamps]]` it asks for the time stamp of every seal of the last 24 hours that
//! lacks one, the seal just stored included, checks each response (AUD-7.7) and stores it as
//! `seals/<seal number>.<service>.tsr` in the seals place and its copy. Then, with
//! `[storage.seals_copy]`, it writes to the copy every object of `seals/` the copy lacks.
//! A service that fails raises `seal_timestamp_failed`, which closes after a round in which every
//! service gave every time stamp asked; a copy that fails raises `seal_copy_failed`, which
//! closes after a round that leaves nothing missing from the copy. The service and the cause
//! go only to the technical log. Neither stops serving nor sealing.

mod alarm;
mod copy;
mod stamps;

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use tokio::runtime::Handle;
use tokio::sync::{Mutex, Notify};

use accipiter_ports::{AuditError, AuditWait, Clock, ObjectStore, Randomness};

use crate::group::Body;
use crate::log::confirmed;
use crate::record;
use crate::seal::seals_prefix;
use crate::timestamp::TimestampAuthority;
use crate::writer::{Joining, Writer};

use alarm::FollowAlarm;
pub use alarm::{SEAL_COPY_FAILED_ALARM, SEAL_TIMESTAMP_FAILED_ALARM};
use stamps::{Listed, Stamping};

/// The signal a sealer gives after each seal it stores.
#[derive(Debug, Clone, Default)]
pub struct SealNotice(Arc<Notify>);

impl SealNotice {
    /// Gives the signal; one signal waits for the next wait when no one waits.
    pub(crate) fn notify(&self) {
        self.0.notify_one();
    }

    /// Waits for the next signal.
    async fn wait(&self) {
        self.0.notified().await;
    }
}

/// What a round of the follower did (OPS-2.12, AUD-7.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FollowRound {
    /// Whether every time stamp asked for was obtained, checked and stored.
    pub timestamps_complete: bool,
    /// Whether the copy holds every seal, `true` without `[storage.seals_copy]`.
    pub copy_complete: bool,
}

/// What a follower keeps between rounds.
struct FollowState {
    /// The `time` of the seals read, in nanoseconds since 1970-01-01 UTC.
    times: BTreeMap<NonZeroU64, i128>,
    copy_alarm: FollowAlarm,
    timestamp_alarm: FollowAlarm,
    /// The changes of the alarms not yet recorded: the type, and `true` for an opening.
    unrecorded: Vec<(&'static str, bool)>,
}

/// The follower of the seals of one replica, over the seals place `P` and the copy `Q`.
pub struct SealFollower<S, C, W, P, Q> {
    writer: Arc<Writer<S, C, W>>,
    seals: P,
    copy: Option<Q>,
    authorities: Vec<TimestampAuthority>,
    randomness: Arc<dyn Randomness>,
    state: Mutex<FollowState>,
}

impl<S, C, W, P, Q> SealFollower<S, C, W, P, Q>
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
    P: ObjectStore,
    Q: ObjectStore,
{
    /// The follower that records its alarms through `writer`.
    pub(crate) fn new(
        writer: Arc<Writer<S, C, W>>,
        seals: P,
        copy: Option<Q>,
        authorities: Vec<TimestampAuthority>,
        randomness: Arc<dyn Randomness>,
    ) -> Self {
        Self {
            writer,
            seals,
            copy,
            authorities,
            randomness,
            state: Mutex::new(FollowState {
                times: BTreeMap::new(),
                copy_alarm: FollowAlarm::new(SEAL_COPY_FAILED_ALARM),
                timestamp_alarm: FollowAlarm::new(SEAL_TIMESTAMP_FAILED_ALARM),
                unrecorded: Vec::new(),
            }),
        }
    }

    /// Runs a round after each signal of `notice`, in the background of the current runtime.
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] outside a runtime.
    pub fn start(self: Arc<Self>, notice: SealNotice) -> Result<(), AuditError>
    where
        P: 'static,
        Q: 'static,
    {
        let runtime = Handle::try_current().map_err(|_| AuditError::Internal)?;
        runtime.spawn(async move {
            loop {
                notice.wait().await;
                let _ = self.round().await;
            }
        });
        Ok(())
    }

    /// Whether the alarms `seal_copy_failed` and `seal_timestamp_failed` are open, in that
    /// order.
    pub async fn alarms_open(&self) -> (bool, bool) {
        let state = self.state.lock().await;
        (state.copy_alarm.is_open(), state.timestamp_alarm.is_open())
    }

    /// One round: the time stamps, then the copy, then the alarms and their records.
    pub async fn round(&self) -> FollowRound {
        let mut state = self.state.lock().await;
        let outcome = self.follow(&mut state).await;
        if !self.authorities.is_empty() {
            Self::report(&mut state, true, outcome.timestamps_complete);
        }
        if self.copy.is_some() {
            Self::report(&mut state, false, outcome.copy_complete);
        }
        self.record_alarms(&mut state).await;
        outcome
    }

    /// Notes the outcome of one alarm, the copy's or (`timestamps`) the time stamps'.
    fn report(state: &mut FollowState, timestamps: bool, succeeded: bool) {
        let alarm = if timestamps {
            &mut state.timestamp_alarm
        } else {
            &mut state.copy_alarm
        };
        if let Some(open) = alarm.report(succeeded) {
            let kind = alarm.kind();
            state.unrecorded.push((kind, open));
        }
    }

    async fn follow(&self, state: &mut FollowState) -> FollowRound {
        let failed = FollowRound {
            timestamps_complete: false,
            copy_complete: false,
        };
        let Ok(prefix) = seals_prefix() else {
            return failed;
        };
        let Ok(entries) = self.seals.list(Some(&prefix)).await else {
            return failed;
        };
        let listed = Listed::of(&entries);
        let now = self.writer.clock.now_utc();
        let mut timestamps_complete = true;
        if !self.authorities.is_empty() {
            match stamps::recent(&self.seals, &listed, &mut state.times, now).await {
                Ok(recent) => {
                    let stamping = Stamping {
                        seals: &self.seals,
                        copy: self.copy.as_ref(),
                        randomness: self.randomness.as_ref(),
                        now,
                    };
                    for authority in &self.authorities {
                        timestamps_complete &=
                            stamping.stamp_all(authority, &recent, &listed).await;
                    }
                }
                Err(()) => timestamps_complete = false,
            }
        }
        let copy_complete = match &self.copy {
            None => true,
            Some(copy) => self.copy_after_stamps(copy, &prefix, entries).await,
        };
        FollowRound {
            timestamps_complete,
            copy_complete,
        }
    }

    /// Copies what the copy lacks, listing the seals place again when time stamps were stored
    /// in this round, so that they are copied too.
    async fn copy_after_stamps(
        &self,
        copy: &Q,
        prefix: &accipiter_ports::ObjectKey,
        entries: Vec<accipiter_ports::ObjectEntry>,
    ) -> bool {
        let entries = if self.authorities.is_empty() {
            entries
        } else {
            match self.seals.list(Some(prefix)).await {
                Ok(entries) => entries,
                Err(_) => return false,
            }
        };
        copy::copy_missing(&self.seals, copy, prefix, &entries).await
    }

    /// Records the changes of the alarms, in order, until one cannot be written (OPS-5.7).
    async fn record_alarms(&self, state: &mut FollowState) {
        while let Some(&(kind, open)) = state.unrecorded.first() {
            let Ok(body) = record::alarm(kind, open) else {
                return;
            };
            if confirmed(&self.writer, Some(Body::clear(body)), Joining::Open)
                .await
                .is_err()
            {
                return;
            }
            state.unrecorded.remove(0);
        }
    }
}

impl<S, C, W, P, Q> std::fmt::Debug for SealFollower<S, C, W, P, Q> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SealFollower")
            .field("services", &self.authorities.len())
            .field("copy", &self.copy.is_some())
            .finish_non_exhaustive()
    }
}
