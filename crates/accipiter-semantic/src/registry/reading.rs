//! Reading the objects of the registry from the durable place.

use accipiter_ports::{ModelEntry, ModelRegistryError, ModelVersion, ObjectStore, Version};

use super::entries::entry;
use super::layout;
use super::records::{PointerRecord, ProposalRecord, RegistrationRecord, decode};

/// The pointer and its version in the store; an empty history and `None` when no version was
/// ever activated.
pub(crate) async fn pointer<S: ObjectStore>(
    store: &S,
) -> Result<(PointerRecord, Option<Version>), ModelRegistryError> {
    match store.read(&layout::pointer()?).await? {
        None => Ok((PointerRecord::default(), None)),
        Some(object) => Ok((decode(&object.bytes)?, Some(object.version))),
    }
}

/// The registration of `version`.
///
/// # Errors
///
/// [`ModelRegistryError::NotFound`] when it is not registered.
pub(crate) async fn registration<S: ObjectStore>(
    store: &S,
    version: &ModelVersion,
) -> Result<RegistrationRecord, ModelRegistryError> {
    let object = store
        .read(&layout::registration(version)?)
        .await?
        .ok_or(ModelRegistryError::NotFound)?;
    decode(&object.bytes)
}

/// The proposal of `version` and its version in the store, if it was ever proposed.
pub(crate) async fn proposal<S: ObjectStore>(
    store: &S,
    version: &ModelVersion,
) -> Result<Option<(ProposalRecord, Version)>, ModelRegistryError> {
    match store.read(&layout::proposal(version)?).await? {
        None => Ok(None),
        Some(object) => Ok(Some((decode(&object.bytes)?, object.version))),
    }
}

/// The registered copy of the model document of `version`.
pub(crate) async fn model<S: ObjectStore>(
    store: &S,
    version: &ModelVersion,
) -> Result<Vec<u8>, ModelRegistryError> {
    store
        .read(&layout::model(version)?)
        .await?
        .map(|object| object.bytes)
        .ok_or(ModelRegistryError::Corrupt)
}

/// The entry of `version` under `pointer`.
///
/// # Errors
///
/// [`ModelRegistryError::NotFound`] when it is not registered.
pub(crate) async fn entry_under<S: ObjectStore>(
    store: &S,
    version: &ModelVersion,
    pointer: &PointerRecord,
) -> Result<ModelEntry, ModelRegistryError> {
    let registration = registration(store, version).await?;
    let proposal = proposal(store, version).await?;
    entry(
        version,
        &registration,
        proposal.as_ref().map(|(record, _)| record),
        pointer,
    )
}
