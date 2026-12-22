//! The audit log as its readers read it (AUD-8): search, "my queries", usage statistics and
//! verification, and the requests of a session that its summary covers (RCP-6.8a), over the durable place and the seals place. The core writes the `audit_read`
//! record of each read before it calls the reader (AUD-2.4).

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditRange, AuditReadError, AuditReader, Clock, MinePage, MineRequest, ObjectStore, PortFuture,
    SearchPage, SearchRequest, SessionRequests, UsageCounts, UsageDays, Verification,
};

use crate::monitor::AuditMonitor;
use crate::seal::SealKeySet;
use crate::search;
use crate::stored;
use crate::timestamp::DeclaredService;
use crate::verify::{SealCopy, VerifySources, verify_installation};

/// The reader of the audit log of a replica, with the copy of the seals `Q` when declared.
pub struct AuditReading<D, S, Q = S> {
    durable: D,
    seals: S,
    monitor: Arc<dyn AuditMonitor>,
    sources: ReadSources<Q>,
}

/// What verification reads besides the two places (AUD-8.3a).
struct ReadSources<Q> {
    copy: Option<(Q, Arc<dyn Clock>, Duration)>,
    services: Vec<DeclaredService>,
}

impl<D: ObjectStore, S: ObjectStore> AuditReading<D, S> {
    /// The reader over the durable place `durable` and the seals place `seals`, which reports a
    /// broken verification to `monitor` (AUD-8.3a).
    pub fn new(durable: D, seals: S, monitor: Arc<dyn AuditMonitor>) -> Self {
        Self {
            durable,
            seals,
            monitor,
            sources: ReadSources {
                copy: None,
                services: Vec::new(),
            },
        }
    }
}

impl<D: ObjectStore, S: ObjectStore, Q: ObjectStore> AuditReading<D, S, Q> {
    /// This reader, verifying each seal against the copy `copy` by the clock `clock` and the
    /// seal interval `interval` (OPS-2.12), and reporting the time stamps of `services`
    /// (AUD-7.8).
    pub fn with_sources<R: ObjectStore>(
        self,
        copy: Option<R>,
        clock: Arc<dyn Clock>,
        interval: Duration,
        services: Vec<DeclaredService>,
    ) -> AuditReading<D, S, R> {
        AuditReading {
            durable: self.durable,
            seals: self.seals,
            monitor: self.monitor,
            sources: ReadSources {
                copy: copy.map(|copy| (copy, clock, interval)),
                services,
            },
        }
    }

    async fn chains(&self) -> Result<Vec<stored::StoredChain>, AuditReadError> {
        stored::chains(&self.durable)
            .await
            .map_err(|_| AuditReadError::Unavailable)
    }

    async fn verified(&self, range: &AuditRange) -> Result<Verification, AuditReadError> {
        let keys = SealKeySet::from_place(&self.seals)
            .await
            .map_err(|_| AuditReadError::Unavailable)?;
        let sources = VerifySources {
            copy: self
                .sources
                .copy
                .as_ref()
                .map(|(place, clock, interval)| SealCopy {
                    place,
                    now: clock.now_utc(),
                    interval: *interval,
                }),
            services: &self.sources.services,
        };
        let verification = verify_installation(&self.durable, &self.seals, &sources, &keys, range)
            .await
            .map_err(|_| AuditReadError::Unavailable)?;
        if verification.discrepancy.is_some() {
            self.monitor.integrity_broken();
        }
        Ok(verification)
    }
}

impl<D: ObjectStore, S: ObjectStore, Q: ObjectStore> AuditReader for AuditReading<D, S, Q> {
    fn search<'a>(
        &'a self,
        request: &'a SearchRequest,
    ) -> PortFuture<'a, Result<SearchPage, AuditReadError>> {
        Box::pin(async move { search::search(&self.chains().await?, request) })
    }

    fn mine<'a>(
        &'a self,
        request: &'a MineRequest,
    ) -> PortFuture<'a, Result<MinePage, AuditReadError>> {
        Box::pin(async move { search::mine(&self.chains().await?, request) })
    }

    fn usage<'a>(
        &'a self,
        days: &'a UsageDays,
    ) -> PortFuture<'a, Result<UsageCounts, AuditReadError>> {
        Box::pin(async move { Ok(search::usage(&self.chains().await?, days)) })
    }

    fn session_requests<'a>(
        &'a self,
        requests: &'a SessionRequests,
    ) -> PortFuture<'a, Result<Vec<RequestId>, AuditReadError>> {
        Box::pin(async move {
            let chains = self.chains().await?;
            Ok(search::session_requests(&chains, requests)
                .into_iter()
                .collect())
        })
    }

    fn verify<'a>(
        &'a self,
        range: &'a AuditRange,
    ) -> PortFuture<'a, Result<Verification, AuditReadError>> {
        Box::pin(self.verified(range))
    }
}

impl<D, S, Q> std::fmt::Debug for AuditReading<D, S, Q> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuditReading")
            .finish_non_exhaustive()
    }
}
