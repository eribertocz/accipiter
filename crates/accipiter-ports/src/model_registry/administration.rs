//! The model registry as the core holds it behind a pointer, for the administration routes
//! (ADM-1.1, ADM-3).

use super::{
    Administrator, ModelEntry, ModelRegistry, ModelRegistryError, ModelVersion, Registration,
};
use crate::{PortFuture, PublicationState};

/// The operations of [`ModelRegistry`] that the administration routes call, in a form the core
/// can hold behind a pointer (ENG-2.2). Every [`ModelRegistry`] is one.
pub trait ModelAdministration: Send + Sync {
    /// [`ModelRegistry::register`].
    ///
    /// # Errors
    ///
    /// As [`ModelRegistry::register`].
    fn register_model<'a>(
        &'a self,
        model: Vec<u8>,
        label: Option<String>,
        publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Registration, ModelRegistryError>>;

    /// [`ModelRegistry::list`].
    ///
    /// # Errors
    ///
    /// As [`ModelRegistry::list`].
    fn list_models<'a>(
        &'a self,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Vec<ModelEntry>, ModelRegistryError>>;

    /// [`ModelRegistry::propose`].
    ///
    /// # Errors
    ///
    /// As [`ModelRegistry::propose`].
    fn propose_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>>;

    /// [`ModelRegistry::approve`].
    ///
    /// # Errors
    ///
    /// As [`ModelRegistry::approve`].
    fn approve_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>>;

    /// [`ModelRegistry::activate`].
    ///
    /// # Errors
    ///
    /// As [`ModelRegistry::activate`].
    fn activate_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>>;
}

impl<R: ModelRegistry> ModelAdministration for R {
    fn register_model<'a>(
        &'a self,
        model: Vec<u8>,
        label: Option<String>,
        publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Registration, ModelRegistryError>> {
        Box::pin(self.register(model, label, publication, by))
    }

    fn list_models<'a>(
        &'a self,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<Vec<ModelEntry>, ModelRegistryError>> {
        Box::pin(self.list(by))
    }

    fn propose_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        Box::pin(self.propose(version, by))
    }

    fn approve_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        Box::pin(self.approve(version, by))
    }

    fn activate_model<'a>(
        &'a self,
        version: &'a ModelVersion,
        publication: &'a PublicationState,
        by: &'a Administrator,
    ) -> PortFuture<'a, Result<ModelEntry, ModelRegistryError>> {
        Box::pin(self.activate(version, publication, by))
    }
}
