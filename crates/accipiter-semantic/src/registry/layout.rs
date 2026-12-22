//! The keys of the registry in the durable place (OPS-2, place table).
//!
//! ```text
//! models/active                         the pointer: every activation, oldest first
//! models/versions/<version>/model       the immutable copy of the model document
//! models/versions/<version>/registration  label, when and who registered it
//! models/versions/<version>/proposal    who proposed and approved it, if anyone
//! ```
//!
//! The copy and the registration are written "only if absent" and never change; the proposal
//! and the pointer are written "only if absent" the first time and "only if unchanged" after
//! (OPS-2.3). Nothing is ever deleted (ADM-3.9).

use accipiter_ports::{ModelRegistryError, ModelVersion, ObjectKey};

/// The prefix of every version.
const VERSIONS: &str = "models/versions";

/// The last segment of the copy of a model.
pub(crate) const MODEL: &str = "model";

/// The last segment of a proposal.
pub(crate) const PROPOSAL: &str = "proposal";

/// The last segment of a registration.
pub(crate) const REGISTRATION: &str = "registration";

fn key(text: &str) -> Result<ObjectKey, ModelRegistryError> {
    ObjectKey::new(text).ok_or(ModelRegistryError::Corrupt)
}

/// The key of the active-model pointer.
pub(crate) fn pointer() -> Result<ObjectKey, ModelRegistryError> {
    key("models/active")
}

/// The prefix under which every version lies.
pub(crate) fn versions() -> Result<ObjectKey, ModelRegistryError> {
    key(VERSIONS)
}

/// The key of the object `name` of `version`.
pub(crate) fn of_version(
    version: &ModelVersion,
    name: &str,
) -> Result<ObjectKey, ModelRegistryError> {
    key(&format!("{VERSIONS}/{version}/{name}"))
}

/// The key of the copy of the model document of `version`.
pub(crate) fn model(version: &ModelVersion) -> Result<ObjectKey, ModelRegistryError> {
    of_version(version, MODEL)
}

/// The key of the registration of `version`.
pub(crate) fn registration(version: &ModelVersion) -> Result<ObjectKey, ModelRegistryError> {
    of_version(version, REGISTRATION)
}

/// The key of the proposal of `version`.
pub(crate) fn proposal(version: &ModelVersion) -> Result<ObjectKey, ModelRegistryError> {
    of_version(version, PROPOSAL)
}

/// The version whose registration is at `key`, or `None` for any other key.
pub(crate) fn registered_version(key: &ObjectKey) -> Option<ModelVersion> {
    let rest = key.as_str().strip_prefix(VERSIONS)?.strip_prefix('/')?;
    let version = rest.strip_suffix(REGISTRATION)?.strip_suffix('/')?;
    ModelVersion::new(version)
}
