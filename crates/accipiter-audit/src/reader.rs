//! The audit log as its readers read it (AUD-8): search, "my queries", usage statistics,
//! verification and the start record a receipt names (RCP-6.2a), over the durable place and the
//! seals place. The core writes the `audit_read` record of each read before it calls the reader
//! (AUD-2.4).

use std::sync::Arc;

use accipiter_ports::{
    AuditLink, AuditRange, AuditReadError, AuditReader, MinePage, MineRequest, ObjectStore,
    PortFuture, SearchPage, SearchRequest, UsageCounts, UsageDays, Verification,
};

use crate::monitor::AuditMonitor;
use crate::seal::SealKeySet;
use crate::search;
use crate::stored;
use crate::verify::verify_places;

/// The reader of the audit log of a replica.
pub struct AuditReading<D, S> {
    durable: D,
    seals: S,
    monitor: Arc<dyn AuditMonitor>,
}

impl<D: ObjectStore, S: ObjectStore> AuditReading<D, S> {
    /// The reader over the durable place `durable` and the seals place `seals`, which reports a
    /// broken verification to `monitor` (AUD-8.3a).
    pub fn new(durable: D, seals: S, monitor: Arc<dyn AuditMonitor>) -> Self {
        Self {
            durable,
            seals,
            monitor,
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
        let verification = verify_places(&self.durable, &self.seals, &keys, range)
            .await
            .map_err(|_| AuditReadError::Unavailable)?;
        if verification.discrepancy.is_some() {
            self.monitor.integrity_broken();
        }
        Ok(verification)
    }
}

impl<D: ObjectStore, S: ObjectStore> AuditReader for AuditReading<D, S> {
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

    fn verify<'a>(
        &'a self,
        range: &'a AuditRange,
    ) -> PortFuture<'a, Result<Verification, AuditReadError>> {
        Box::pin(self.verified(range))
    }

    fn is_kept_start<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<bool, AuditReadError>> {
        Box::pin(async move {
            crate::kept_start::is_kept_start(&self.durable, request_id, link)
                .await
                .map_err(|_| AuditReadError::Unavailable)
        })
    }
}

impl<D, S> std::fmt::Debug for AuditReading<D, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuditReading")
            .finish_non_exhaustive()
    }
}
