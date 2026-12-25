//! The sealer of a replica: every `audit.seal_interval_seconds` and on shutdown, one seal of
//! every chain with new records (AUD-7.1, AUD-7.6), stored only in the seals place (AUD-7.3),
//! with the alarm and the stop of AUD-7.4 when it cannot be stored.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Mutex;

use accipiter_ports::{
    AuditError, AuditEvent, AuditWait, Clock, ConditionalWrite, ObjectStore, Status, SystemAction,
    SystemEvent,
};

use super::document::{self, NewSeal};
use super::key::SealKey;
use super::monitor::SealingMonitor;
use super::settings::SealSettings;
use super::state::SealState;
use crate::follow::SealNotice;
use crate::log::AuditLog;

/// What a round of sealing did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealRound {
    /// It stored the seal of this number.
    Stored(NonZeroU64),
    /// No chain had records after the seals: there was nothing to seal.
    NothingNew,
    /// Another replica stored a seal since the last round: this interval is sealed (AUD-7.6).
    SealedByAnother,
}

/// Why a round runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Occasion {
    /// The interval passed.
    Interval,
    /// The replica stops, after the final record of its chain (AUD-6.4).
    Shutdown,
}

/// The sealer of the audit log of one replica, over the seals place `P` (AUD-7.3): the place
/// offers adding and reading only, and a seal is written only if absent (OPS-2.3).
pub struct Sealer<S, C, W, P> {
    log: Arc<AuditLog<S, C, W>>,
    seals: P,
    key: SealKey,
    settings: SealSettings,
    monitor: Arc<dyn SealingMonitor>,
    state: Mutex<SealState>,
    stopped: AtomicBool,
    notice: SealNotice,
}

impl<S, C, W, P> Sealer<S, C, W, P>
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
    W: AuditWait + 'static,
    P: ObjectStore,
{
    /// The sealer of `log`, storing in `seals`, signing with `key` (AUD-7.2), as `settings`
    /// states, reporting the delay and the alarm to `monitor`. From now, `log` stops recording
    /// once no seal is stored for longer than `audit.seal_max_delay_seconds` (AUD-7.4, AUD-1.2).
    #[must_use]
    pub fn new(
        log: Arc<AuditLog<S, C, W>>,
        seals: P,
        key: SealKey,
        settings: SealSettings,
        monitor: Arc<dyn SealingMonitor>,
    ) -> Self {
        log.sealing
            .arm(log.writer.clock.now_monotonic(), settings.max_delay());
        Self {
            log,
            seals,
            key,
            settings,
            monitor,
            state: Mutex::new(SealState::default()),
            stopped: AtomicBool::new(false),
            notice: SealNotice::default(),
        }
    }

    /// [`Self::new`], running every `audit.seal_interval_seconds` in the background of the
    /// current runtime from now ([`Self::run`]).
    ///
    /// # Errors
    ///
    /// [`AuditError::Internal`] outside a runtime, where it cannot run.
    pub fn start(
        log: Arc<AuditLog<S, C, W>>,
        seals: P,
        key: SealKey,
        settings: SealSettings,
        monitor: Arc<dyn SealingMonitor>,
    ) -> Result<Arc<Self>, AuditError>
    where
        P: 'static,
    {
        let runtime = Handle::try_current().map_err(|_| AuditError::Internal)?;
        let sealer = Arc::new(Self::new(log, seals, key, settings, monitor));
        let running = Arc::clone(&sealer);
        runtime.spawn(async move { running.run().await });
        Ok(sealer)
    }

    /// The `kid` of the key that signs the seals (AUD-7.1a).
    #[must_use]
    pub fn kid(&self) -> &str {
        self.key.kid()
    }

    /// The key that signs the seals, which also signs the summaries of the expiry (AUD-7.2,
    /// AUD-9.3a).
    #[must_use]
    pub const fn key(&self) -> &SealKey {
        &self.key
    }

    /// The signal given after each seal this sealer stores, for its follower (OPS-2.12,
    /// AUD-7.5).
    #[must_use]
    pub fn notice(&self) -> SealNotice {
        self.notice.clone()
    }

    /// The time since the last stored seal (AUD-7.4).
    #[must_use]
    pub fn delay(&self) -> Duration {
        self.log
            .sealing
            .delay(self.log.writer.clock.now_monotonic())
    }

    /// One round of the interval: a seal of every chain with records after the seals, unless
    /// another replica stored one since the last round (AUD-7.1, AUD-7.6). A stored seal is
    /// followed by the `system` record `seal_issued` (AUD-3.5).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when the seals place or the durable place cannot be read or
    /// the seal cannot be stored; the alarm of the seal delay is raised, and the next round
    /// seals every chain this one should have (AUD-7.4).
    pub async fn tick(&self) -> Result<SealRound, AuditError> {
        self.round(Occasion::Interval).await
    }

    /// The orderly shutdown of the audit log: the final record of the chain, then the last seal
    /// (AUD-6.4, AUD-7.1). The chain is closed, so no `seal_issued` record follows that seal.
    /// No round of the interval runs after it.
    ///
    /// # Errors
    ///
    /// The failure of the final record, or else of the last seal.
    pub async fn shutdown(&self) -> Result<SealRound, AuditError> {
        self.stopped.store(true, Ordering::Release);
        let closed = self.log.close().await;
        let sealed = self.round(Occasion::Shutdown).await;
        closed?;
        sealed
    }

    /// Runs a round every `audit.seal_interval_seconds`, waiting through the wait of the log,
    /// until [`Self::shutdown`].
    pub async fn run(&self) {
        while !self.stopped.load(Ordering::Acquire) {
            self.log.writer.wait.wait(self.settings.interval()).await;
            if self.stopped.load(Ordering::Acquire) {
                break;
            }
            let _ = self.tick().await;
        }
    }

    /// One round, then the report of the sealing delay, and of the alarm when it failed
    /// (AUD-7.4, OPS-5.7).
    async fn round(&self, occasion: Occasion) -> Result<SealRound, AuditError> {
        let mut state = self.state.lock().await;
        let outcome = self.seal(&mut state, occasion).await;
        let clock = &self.log.writer.clock;
        if outcome.is_ok() {
            self.log.sealing.stored(clock.now_monotonic());
            state.alarmed = false;
        } else if !std::mem::replace(&mut state.alarmed, true) {
            self.monitor.seal_delayed();
        }
        self.monitor
            .sealing_delay(self.log.sealing.delay(clock.now_monotonic()));
        outcome
    }

    /// Reads the seals stored since the last round, then stores the next seal of every chain
    /// with new records. A number already written by another replica is read, and the seal
    /// goes after it (AUD-7.1a, AUD-7.6).
    async fn seal(
        &self,
        state: &mut SealState,
        occasion: Occasion,
    ) -> Result<SealRound, AuditError> {
        let by_another = state.refresh(&self.seals).await?;
        if by_another && occasion == Occasion::Interval {
            return Ok(SealRound::SealedByAnother);
        }
        state.heads.refresh(&self.log.writer.store).await?;
        loop {
            let chains = state.unsealed();
            if chains.is_empty() {
                return Ok(SealRound::NothingNew);
            }
            let number = state.next_number()?;
            let seal = NewSeal {
                number,
                prev_seal_hash: state.last_hash.as_deref(),
                time: self.log.writer.clock.now_utc(),
                chains: &chains,
            };
            let bytes = document::write(&seal, &self.key)?;
            let key = document::seal_key(number)?;
            match self.seals.create(&key, bytes.clone()).await {
                Ok(ConditionalWrite::Written(_)) => {
                    let covered = chains.into_iter().map(|head| (head.chain_id, head.seq));
                    state.accept(number, covered, &bytes);
                    self.notice.notify();
                    self.issued(occasion).await;
                    return Ok(SealRound::Stored(number));
                }
                Ok(ConditionalWrite::Rejected) => state.read_seal(&self.seals, number).await?,
                Err(_) => return Err(AuditError::Unavailable),
            }
        }
    }

    /// Notes that a seal is stored, and records `seal_issued` in a chain still open. A record
    /// that cannot be written does not undo the seal: the log is then unavailable on its own
    /// (AUD-1.2).
    async fn issued(&self, occasion: Occasion) {
        self.log
            .sealing
            .stored(self.log.writer.clock.now_monotonic());
        if occasion == Occasion::Interval {
            let event = AuditEvent::System(SystemEvent {
                action: SystemAction::SealIssued,
                status: Status::Ok,
            });
            let _ = self.log.record(&event).await;
        }
    }
}
