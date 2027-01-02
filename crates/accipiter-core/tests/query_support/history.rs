//! Test implementations of what the detailed levels of a receipt and the comparison read: the
//! records of the kept requests with their sealed parts, the registered model versions and the
//! adopted publications.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_core::Regeneration;
use accipiter_ports::{
    AdoptedPublications, AdoptionLookupError, AuditLink, AuditReadError, KeptRequest,
    ListedPublication, ManifestId, ModelRegistryError, ModelVersion, ModelVersions, PortFuture,
    RequestHistory, SealedContent,
};

/// The kept requests, each with its decrypted sealed part; a test can make it unavailable.
#[derive(Default)]
pub struct TestHistory {
    pub requests: Mutex<Vec<(String, KeptRequest, SealedContent)>>,
    pub unseals: AtomicUsize,
    pub unavailable: AtomicBool,
}

impl TestHistory {
    pub fn unseals(&self) -> usize {
        self.unseals.load(Ordering::SeqCst)
    }
}

impl RequestHistory for TestHistory {
    fn kept_request<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<Option<KeptRequest>, AuditReadError>> {
        let record = format!("{}:{}", link.chain_id, link.seq);
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(AuditReadError::Unavailable)
        } else {
            Ok(self
                .requests
                .lock()
                .unwrap()
                .iter()
                .find(|(id, kept, _)| id == request_id && kept.record() == record)
                .map(|(_, kept, _)| kept.clone()))
        };
        Box::pin(async move { outcome })
    }

    fn unseal<'a>(
        &'a self,
        request: &'a KeptRequest,
    ) -> PortFuture<'a, Result<SealedContent, AuditReadError>> {
        self.unseals.fetch_add(1, Ordering::SeqCst);
        let outcome = self
            .requests
            .lock()
            .unwrap()
            .iter()
            .find(|(_, kept, _)| kept.record() == request.record())
            .map(|(_, _, sealed)| sealed.clone())
            .ok_or(AuditReadError::Internal);
        Box::pin(async move { outcome })
    }
}

/// The registered model versions, by version.
#[derive(Default)]
pub struct TestVersions(pub Mutex<BTreeMap<String, Vec<u8>>>);

impl ModelVersions for TestVersions {
    fn model_content<'a>(
        &'a self,
        version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        let outcome = self
            .0
            .lock()
            .unwrap()
            .get(version.as_str())
            .cloned()
            .ok_or(ModelRegistryError::NotFound);
        Box::pin(async move { outcome })
    }
}

/// The adopted publications, read again from the catalog.
/// The list and whether it cannot be read.
#[derive(Default)]
pub struct TestAdoptions(pub Mutex<Vec<ListedPublication>>, pub AtomicBool);

impl AdoptedPublications for TestAdoptions {
    fn by_manifest_id<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<ListedPublication>, AdoptionLookupError>> {
        if self.1.load(Ordering::SeqCst) {
            return Box::pin(async { Err(AdoptionLookupError::StorageUnavailable) });
        }
        let found = self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|listed| listed.entry().manifest_id() == manifest_id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn by_instant(
        &self,
        _at: accipiter_ports::UtcTimestamp,
    ) -> PortFuture<'_, Result<Option<ListedPublication>, AdoptionLookupError>> {
        Box::pin(async { Ok(None) })
    }
}

/// The test implementations of what the regeneration reads.
#[derive(Default)]
pub struct Regenerated {
    pub history: Arc<TestHistory>,
    pub versions: Arc<TestVersions>,
    pub adoptions: Arc<TestAdoptions>,
}

impl Regenerated {
    /// The component of the data request path over them.
    pub fn components(&self) -> Regeneration {
        Regeneration {
            history: self.history.clone(),
            model_versions: self.versions.clone(),
            adoptions: self.adoptions.clone(),
        }
    }
}
