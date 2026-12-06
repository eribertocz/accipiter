//! A model registry in memory, which counts the start records written before each call
//! (ADM-1.2).

use std::sync::{Arc, Mutex};

use accipiter_ports::{
    Administrator, AuditEvent, ModelAdministration, ModelEntry, ModelRegistryError, ModelStatus,
    ModelVersion, PortFuture, PublicationState, Registration, UtcTimestamp,
};

use super::TestAudit;

/// One call of the registry: its name and the start records already confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryCall {
    pub name: &'static str,
    pub starts_before: usize,
}

/// A registry that answers the entry of the version it is asked for, or `refusal`.
pub struct TestRegistry {
    pub audit: Arc<TestAudit>,
    pub calls: Mutex<Vec<RegistryCall>>,
    pub refusal: Mutex<Option<ModelRegistryError>>,
}

impl TestRegistry {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            calls: Mutex::new(Vec::new()),
            refusal: Mutex::new(None),
        }
    }

    pub fn calls(&self) -> Vec<RegistryCall> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, name: &'static str) -> Result<(), ModelRegistryError> {
        let starts_before = self
            .audit
            .events()
            .iter()
            .filter(|event| matches!(event, AuditEvent::AdminStart(_)))
            .count();
        self.calls.lock().unwrap().push(RegistryCall {
            name,
            starts_before,
        });
        self.refusal.lock().unwrap().clone().map_or(Ok(()), Err)
    }
}

/// The entry of `version`, registered by `by`.
pub fn entry(version: &ModelVersion, by: &Administrator) -> ModelEntry {
    ModelEntry {
        version: version.clone(),
        label: None,
        registered_at: UtcTimestamp::from_unix_nanoseconds(0),
        registered_by: by.clone(),
        status: ModelStatus::Registered,
        proposed_by: None,
        approved_by: None,
        activations: Vec::new(),
    }
}

/// The version of every registered model.
pub fn registered_version() -> ModelVersion {
    ModelVersion::new(&"b".repeat(64)).unwrap()
}

impl ModelAdministration for TestRegistry {
    fn register_model<'a>(
        &'a self,
        _model: Vec<u8>,
        _label: Option<String>,
        _publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Registration, ModelRegistryError>> {
        let outcome = self
            .call("register")
            .map(|()| Registration::Created(entry(&registered_version(), by)));
        Box::pin(async move { outcome })
    }

    fn list_models<'a>(
        &'a self,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Vec<ModelEntry>, ModelRegistryError>> {
        let outcome = self
            .call("list")
            .map(|()| vec![entry(&registered_version(), by)]);
        Box::pin(async move { outcome })
    }

    fn propose_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let outcome = self.call("propose").map(|()| entry(version, by));
        Box::pin(async move { outcome })
    }

    fn approve_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let outcome = self.call("approve").map(|()| entry(version, by));
        Box::pin(async move { outcome })
    }

    fn activate_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        _publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let outcome = self.call("activate").map(|()| entry(version, by));
        Box::pin(async move { outcome })
    }
}
