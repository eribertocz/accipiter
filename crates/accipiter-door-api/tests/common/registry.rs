//! A model registry in memory, reached by the door only through the core (ADM-3).

use std::collections::BTreeMap;
use std::sync::Mutex;

use accipiter_core::UtcTimestamp;
use accipiter_core::interfaces::{
    Activation, Administrator, ModelAdministration, ModelDiagnostic, ModelEntry,
    ModelRegistryError, ModelStatus, ModelVersion, PortFuture, PublicationState, Registration,
};

/// The registered versions. The version of a model is its length, as a hexadecimal digit,
/// repeated 64 times; every registration happens at the instant 0.
#[derive(Default)]
pub struct TestRegistry {
    pub entries: Mutex<BTreeMap<ModelVersion, ModelEntry>>,
}

/// The one model Menura does not validate (ADM-3.1).
pub const INVALID_MODEL: &[u8] = b"model: [";

/// The version of the model `model`.
pub fn version_of(model: &[u8]) -> ModelVersion {
    let digit = format!("{:x}", model.len() % 16);
    ModelVersion::new(&digit.repeat(64)).unwrap()
}

impl TestRegistry {
    fn change(
        &self,
        version: &ModelVersion,
        change: impl FnOnce(&mut ModelEntry) -> Result<(), ModelRegistryError>,
    ) -> Result<ModelEntry, ModelRegistryError> {
        let mut entries = self.entries.lock().unwrap();
        let entry = entries
            .get_mut(version)
            .ok_or(ModelRegistryError::NotFound)?;
        change(entry)?;
        Ok(entry.clone())
    }
}

impl ModelAdministration for TestRegistry {
    fn register_model<'a>(
        &'a self,
        model: Vec<u8>,
        label: Option<String>,
        _publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Registration, ModelRegistryError>> {
        if model == INVALID_MODEL {
            let invalid = ModelRegistryError::Invalid(vec![ModelDiagnostic {
                code: "E0-READ-01".to_owned(),
                message: "The model is not valid YAML.".to_owned(),
            }]);
            return Box::pin(async move { Err(invalid) });
        }
        let version = version_of(&model);
        let mut entries = self.entries.lock().unwrap();
        let registration = if let Some(entry) = entries.get(&version) {
            Registration::AlreadyRegistered(entry.clone())
        } else {
            let entry = ModelEntry {
                version: version.clone(),
                label,
                registered_at: UtcTimestamp::from_unix_nanoseconds(0),
                registered_by: by.clone(),
                status: ModelStatus::Registered,
                proposed_by: None,
                approved_by: None,
                activations: Vec::new(),
            };
            entries.insert(version, entry.clone());
            Registration::Created(entry)
        };
        Box::pin(async move { Ok(registration) })
    }

    fn list_models<'a>(
        &'a self,
        _by: &'a Administrator,
    ) -> PortFuture<'a, Result<Vec<ModelEntry>, ModelRegistryError>> {
        let entries = self.entries.lock().unwrap().values().cloned().collect();
        Box::pin(async move { Ok(entries) })
    }

    fn propose_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let changed = self.change(version, |entry| {
            entry.proposed_by = Some(by.clone());
            entry.approved_by = None;
            Ok(())
        });
        Box::pin(async move { changed })
    }

    fn approve_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let changed = self.change(version, |entry| match &entry.proposed_by {
            None => Err(ModelRegistryError::NotProposed),
            Some(proposer) if proposer == by => Err(ModelRegistryError::SecondApproverRequired),
            Some(_) => {
                entry.approved_by = Some(by.clone());
                Ok(())
            }
        });
        Box::pin(async move { changed })
    }

    fn activate_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        _publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        let changed = self.change(version, |entry| {
            entry.status = ModelStatus::Active;
            entry.activations.push(Activation {
                activated_at: UtcTimestamp::from_unix_nanoseconds(1_000),
                activated_by: by.clone(),
                deactivated_at: None,
            });
            Ok(())
        });
        Box::pin(async move { changed })
    }
}
