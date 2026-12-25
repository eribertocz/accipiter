//! What stage 4 pins: the active model and the current publication at that instant (REC-5.2).

use crate::{
    ActiveModelState, ManifestId, ModelRegistry, ModelRegistryError, PortFuture, PublicationState,
};

/// The active model, as the request path reads it (ADM-3.5, ADM-3.10).
pub trait ActiveModels: Send + Sync {
    /// The active model now.
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError`] when it cannot be read.
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>>;
}

impl<R: ModelRegistry> ActiveModels for R {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        Box::pin(self.active())
    }
}

/// The publication offered now, as the request path reads it (SES-6.2, REC-5.3).
pub trait CurrentPublication: Send + Sync {
    /// The publication offered now.
    fn current(&self) -> PublicationState;

    /// Whether the publication `manifest_id` has the marker of a withdrawn one, by the last
    /// markers read (SES-6.8).
    fn is_withdrawn(&self, manifest_id: &ManifestId) -> bool;
}

/// A publication fixed at start-up: 0.3.0 reads one publication adopted at start-up (RCP-2.10).
impl CurrentPublication for PublicationState {
    fn current(&self) -> PublicationState {
        self.clone()
    }

    fn is_withdrawn(&self, _manifest_id: &ManifestId) -> bool {
        false
    }
}
