//! Every registered version of the model, readable by its version (SES-6.7, ADM-3.9).

use super::{ModelRegistryError, ModelVersion};
use crate::PortFuture;

/// The registered versions of the model, read by version, whether active or not: a session that
/// pins a version reads it for as long as the session may exist (SES-6.7).
pub trait ModelVersions: Send + Sync {
    /// The model document of `version`, exactly as registered, whether it is the active version,
    /// a version that was active before, or one never activated.
    ///
    /// # Errors
    ///
    /// [`ModelRegistryError::NotFound`] when `version` is not registered;
    /// [`ModelRegistryError::Storage`] when the durable place fails.
    fn model_content<'a>(
        &'a self,
        version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>>;
}
