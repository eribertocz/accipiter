//! What one identity may ask of a model: Menura's public `describe` (DIS-1.1), and which elements
//! of the model hold personal data (DIS-1.5a).

use std::sync::{Arc, Mutex, PoisonError, Weak};

use accipiter_ports::{
    CatalogDocuments, CompileFailure, CompilerDocument, DescribeAnswer, DescribeFailure,
    DescribeRequest, DescribedModel, ModelDescriber, ModelDescription, ModelPrivacy,
    ModelRegistryError, ModelVersion, ModelVersions, PersonalMarks, PortFuture,
};
use menura_core::{DescribeResult, Handle, ModelDescriptionDocument, describe, description_json};
use tokio::sync::OnceCell;

use crate::compiler::{rejected, security_context};
use crate::inputs::LoadedModel;
use crate::loaded::Key;
use crate::{LoadedModels, PersonalDataMarks};

/// What the registry and Menura made of one stored version: the model, loaded, or `None` for one
/// that the registry does not hold whole or that Menura does not load.
type Read = Result<Option<LoadedModel>, ModelRegistryError>;

/// Describes models with Menura, reading the registered versions from the registry unless they
/// are already loaded. Simultaneous requests for one version read it once.
pub struct SemanticDescriber {
    versions: Arc<dyn ModelVersions>,
    loaded: Arc<LoadedModels>,
    /// The versions being read: each stays while a request holds it.
    reading: Mutex<Vec<(Key, Weak<OnceCell<Read>>)>>,
}

impl SemanticDescriber {
    /// A describer that reads the content of a stored version from `versions` and shares the
    /// models `loaded`.
    #[must_use]
    pub fn new(versions: Arc<dyn ModelVersions>, loaded: Arc<LoadedModels>) -> Self {
        Self {
            versions,
            loaded,
            reading: Mutex::default(),
        }
    }

    /// The models already loaded.
    pub(crate) fn loaded(&self) -> &LoadedModels {
        &self.loaded
    }

    /// The model `model`, loaded against `catalog`. A description reads no catalog state (Menura
    /// DSC-3.5), so the handle has none.
    async fn model(&self, model: DescribedModel<'_>, catalog: &CatalogDocuments) -> Read {
        let version = match model {
            DescribedModel::Read(model) => {
                return Ok(self.loaded.active_awaited(model, catalog).await);
            }
            DescribedModel::Stored(version) => version,
        };
        let key = Key::new(version, catalog);
        if let Some(known) = self.loaded.known(&key) {
            return Ok(known.ok());
        }
        let reading = self.reading(&key);
        let read = reading.get_or_init(|| self.read(version, &key, catalog));
        read.await.clone()
    }

    /// The reading of `key` in progress, or a new one. The list is not locked while a version is
    /// read, and a request that is dropped leaves the reading to those that wait for it.
    fn reading(&self, key: &Key) -> Arc<OnceCell<Read>> {
        let mut list = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|(_, reading)| reading.strong_count() > 0);
        let mut held = list.iter().filter(|(held, _)| held == key);
        if let Some(reading) = held.find_map(|(_, reading)| reading.upgrade()) {
            return reading;
        }
        let reading = Arc::default();
        list.push((key.clone(), Arc::downgrade(&reading)));
        reading
    }

    /// The model `version`, read from the registry and loaded, unless it was meanwhile.
    async fn read(&self, version: &ModelVersion, key: &Key, catalog: &CatalogDocuments) -> Read {
        if let Some(known) = self.loaded.known(key) {
            return Ok(known.ok());
        }
        match self.versions.model_content(version).await {
            Ok(content) => Ok(self.loaded.of_content(key, &content, catalog).await),
            Err(ModelRegistryError::NotFound | ModelRegistryError::Corrupt) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn answer(
        &self,
        request: DescribeRequest<'_>,
    ) -> Result<DescribeAnswer, DescribeFailure> {
        let context = security_context(request.identity).map_err(DescribeFailure::Compiler)?;
        let model = self.model(request.model, request.catalog).await;
        match model.map_err(DescribeFailure::Registry)? {
            Some(model) => described(&model.handle, &context)
                .map(DescribeAnswer::Described)
                .map_err(DescribeFailure::Compiler),
            None => Ok(DescribeAnswer::Unreadable),
        }
    }
}

impl ModelDescriber for SemanticDescriber {
    fn describe<'a>(
        &'a self,
        request: DescribeRequest<'a>,
    ) -> PortFuture<'a, Result<DescribeAnswer, DescribeFailure>> {
        Box::pin(self.answer(request))
    }
}

/// With the calculation of the masks of the audit log ([`PersonalDataMarks`]), over the same loaded
/// models: a model described just before is not read again.
impl ModelPrivacy for SemanticDescriber {
    fn marks<'a>(
        &'a self,
        version: &'a ModelVersion,
        catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Result<Arc<dyn PersonalMarks>, ModelRegistryError>> {
        Box::pin(async move {
            let model = self.model(DescribedModel::Stored(version), catalog).await?;
            let inputs = match model {
                Some(model) => model.inputs_awaited().await,
                None => None,
            };
            let marks = PersonalDataMarks::of(inputs.as_deref(), catalog.personal_columns());
            Ok(Arc::new(marks) as _)
        })
    }
}

/// The description of the model of `handle` for the security context document `context`.
fn described(handle: &Handle, context: &[u8]) -> Result<ModelDescription, CompileFailure> {
    match describe(handle, context) {
        DescribeResult::Description(document) => description(&document),
        DescribeResult::Error(error) => Err(rejected(error)),
        _ => Err(CompileFailure::Internal),
    }
}

fn description(document: &ModelDescriptionDocument) -> Result<ModelDescription, CompileFailure> {
    let text = description_json(document).map_err(|_| CompileFailure::Internal)?;
    Ok(ModelDescription {
        model_hash: document.model_hash.as_str().to_owned(),
        security_fingerprint: document.security_fingerprint.as_str().to_owned(),
        document: CompilerDocument::new(text.into_bytes()),
    })
}
