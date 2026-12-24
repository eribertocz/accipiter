//! The compiler and the discover functions of a replica that adopts nothing by itself: a test
//! says what each request is pinned to.

use std::sync::Arc;

use accipiter_catalog::SearchSettings;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModelState, ActiveModels, AuditError, AuditEvent, AuditTrail, CurrentPublication,
    DiscoverSettings, ManifestId, ModelRegistryError, ModelVersions, PortFuture, PublicationState,
    RecordPosition,
};
use accipiter_semantic::SemanticCompiler;

use crate::discover_support::{DiscoverSources, over};

/// The compiler and the components of the discover functions, which share the loaded models,
/// with the settings `settings`.
pub fn over_models(
    versions: Arc<dyn ModelVersions>,
    settings: DiscoverSettings,
) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let (compiler, discover, _) = over(unwatched(versions), settings);
    (compiler, discover)
}

/// The sources of a replica that adopts nothing by itself, for tests that say what each request
/// is pinned to.
pub fn unwatched(versions: Arc<dyn ModelVersions>) -> DiscoverSources {
    DiscoverSources {
        versions,
        models: Arc::new(Unwatched),
        publication: Arc::new(Unwatched),
        audit: Arc::new(Unwatched),
        usage: SearchSettings::default().usage,
    }
}

/// A replica without a model or a publication, whose fields searched by value nobody follows.
struct Unwatched;

impl ActiveModels for Unwatched {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        Box::pin(async { Ok(ActiveModelState::None) })
    }
}

impl CurrentPublication for Unwatched {
    fn current(&self) -> PublicationState {
        PublicationState::None
    }

    fn is_withdrawn(&self, _manifest_id: &ManifestId) -> bool {
        false
    }
}

impl AuditTrail for Unwatched {
    fn record<'a>(
        &'a self,
        _event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        Box::pin(async { Err(AuditError::Unavailable) })
    }
}
