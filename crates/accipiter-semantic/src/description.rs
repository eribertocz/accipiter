//! What one identity may ask of a model: Menura's public `describe` (DIS-1.1).

use std::sync::Arc;

use accipiter_ports::{
    CompileFailure, CompilerDocument, DescribeAnswer, DescribeFailure, DescribeRequest,
    DescribedModel, ModelDescriber, ModelDescription, ModelRegistryError, ModelVersions,
    PortFuture,
};
use menura_core::{DescribeResult, Handle, ModelDescriptionDocument, describe, description_json};

use crate::LoadedModels;
use crate::compiler::{rejected, security_context};

/// Describes models with Menura, reading the registered versions from the registry unless they
/// are already loaded.
pub struct SemanticDescriber {
    versions: Arc<dyn ModelVersions>,
    loaded: Arc<LoadedModels>,
}

impl SemanticDescriber {
    /// A describer that reads the content of a stored version from `versions` and shares the
    /// models `loaded`.
    #[must_use]
    pub fn new(versions: Arc<dyn ModelVersions>, loaded: Arc<LoadedModels>) -> Self {
        Self { versions, loaded }
    }

    /// The models already loaded.
    pub(crate) fn loaded(&self) -> &LoadedModels {
        &self.loaded
    }

    /// The model of `request`, loaded; `None` for one that the registry does not hold whole or
    /// that Menura does not load. A description reads no catalog state (Menura DSC-3.5), so the
    /// handle has none.
    async fn model(
        &self,
        request: &DescribeRequest<'_>,
    ) -> Result<Option<Handle>, DescribeFailure> {
        let version = match request.model {
            DescribedModel::Read(model) => return Ok(self.loaded.active(model, request.catalog)),
            DescribedModel::Stored(version) => version,
        };
        if let Some(handle) = self.loaded.held(version, request.catalog) {
            return Ok(Some(handle));
        }
        match self.versions.model_content(version).await {
            Ok(content) => Ok(self.loaded.of_content(version, &content, request.catalog)),
            Err(ModelRegistryError::NotFound | ModelRegistryError::Corrupt) => Ok(None),
            Err(error) => Err(DescribeFailure::Registry(error)),
        }
    }

    async fn answer(
        &self,
        request: DescribeRequest<'_>,
    ) -> Result<DescribeAnswer, DescribeFailure> {
        let context = security_context(request.identity).map_err(DescribeFailure::Compiler)?;
        match self.model(&request).await? {
            Some(handle) => described(&handle, &context)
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

/// The description of the model of `handle` for the security context document `context`.
fn described(handle: &Handle, context: &[u8]) -> Result<ModelDescription, CompileFailure> {
    match describe(handle, context) {
        DescribeResult::Description(document) => description(&document),
        DescribeResult::Error(error) => Err(rejected(error)),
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
