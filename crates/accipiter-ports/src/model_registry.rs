//! The model registry and the active-model pointer, as the core and the door use them (ADM-3).
//!
//! `accipiter-semantic` implements [`ModelRegistry`] over the durable place. Every operation
//! takes the [`Administrator`] that performs it. [`ModelVersions`] reads any registered version,
//! active or not (SES-6.7).

mod active;
mod administration;
mod administrator;
mod entry;
mod error;
mod version;
mod versions;

use std::future::Future;

pub use active::{ActiveModel, ActiveModelState};
pub use administration::ModelAdministration;
pub use administrator::Administrator;
pub use entry::{Activation, ModelEntry, ModelStatus, Registration};
pub use error::{ModelDiagnostic, ModelRegistryError};
pub use version::ModelVersion;
pub use versions::ModelVersions;

use crate::publication::PublicationState;

/// The registered versions of the model and the pointer to the active one (ADM-3).
///
/// It offers no operation that deletes a version (ADM-3.9).
pub trait ModelRegistry: Send + Sync {
    /// Registers the model document `model`, with the informative `label`, by `by` (ADM-3.1,
    /// ADM-3.2). It is validated against the catalog schema of `publication`; its version is
    /// its `model_hash`, and an immutable copy of it is kept. The same content registered again
    /// gives the same version, [`Registration::AlreadyRegistered`], and the first copy stays.
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::NoDataPublication`] without an adopted publication;
    /// [`ModelRegistryError::Invalid`] when the model does not validate, and then nothing is
    /// stored; [`ModelRegistryError::Storage`] when the durable place fails.
    fn register(
        &self,
        model: Vec<u8>,
        label: Option<String>,
        publication: &PublicationState,
        by: &Administrator,
    ) -> impl Future<Output = Result<Registration, ModelRegistryError>> + Send;

    /// Every registered version, newest registration first (ADM-3.3), as seen by `by`.
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::Storage`] when the durable place fails.
    fn list(
        &self,
        by: &Administrator,
    ) -> impl Future<Output = Result<Vec<ModelEntry>, ModelRegistryError>> + Send;

    /// The entry of `version` (ADM-3.3), as seen by `by`.
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::NotFound`] when it is not registered.
    fn entry(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> impl Future<Output = Result<ModelEntry, ModelRegistryError>> + Send;

    /// Records that `by` proposes `version` for activation, replacing any earlier proposal of it
    /// and its approval (ADM-3.4).
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::NotFound`]; [`ModelRegistryError::ActivationConflict`] when the
    /// entry changed at the same time.
    fn propose(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> impl Future<Output = Result<ModelEntry, ModelRegistryError>> + Send;

    /// Records that `by` approves the proposal of `version` (ADM-3.4).
    ///
    /// # Errors
    ///
    /// In this order: [`ModelRegistryError::NotFound`], [`ModelRegistryError::NotProposed`],
    /// [`ModelRegistryError::SecondApproverRequired`] when `by` is the proposer (IDN-2.5);
    /// [`ModelRegistryError::ActivationConflict`] when the entry changed at the same time.
    fn approve(
        &self,
        version: &ModelVersion,
        by: &Administrator,
    ) -> impl Future<Output = Result<ModelEntry, ModelRegistryError>> + Send;

    /// Activates `version`, by `by`, atomically for every replica (ADM-3.4, ADM-3.5). Activating
    /// the active version changes nothing and answers its entry.
    ///
    /// # Errors
    ///
    /// In this order: [`ModelRegistryError::NotFound`],
    /// [`ModelRegistryError::NoDataPublication`], [`ModelRegistryError::Incompatible`] against
    /// `publication` in strict mode (SES-6.3), [`ModelRegistryError::SecondApproverRequired`]
    /// when the configuration requires an approval it lacks;
    /// [`ModelRegistryError::ActivationConflict`] when another activation won, and then nothing
    /// changed.
    fn activate(
        &self,
        version: &ModelVersion,
        publication: &PublicationState,
        by: &Administrator,
    ) -> impl Future<Output = Result<ModelEntry, ModelRegistryError>> + Send;

    /// The active model, read again from the durable place at most every 5 seconds (ADM-3.5);
    /// [`ActiveModelState::None`] when no version was ever activated (ADM-3.10).
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::Storage`] when the durable place fails.
    fn active(&self) -> impl Future<Output = Result<ActiveModelState, ModelRegistryError>> + Send;
}
