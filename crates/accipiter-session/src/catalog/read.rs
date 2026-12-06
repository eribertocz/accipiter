//! Reading a publication from the Mergus catalog: the pointer, the manifest it names, checked
//! against its contract, and the catalog documents the manifest names (SES-6.2, SES-6.6).

use accipiter_ports::{CatalogDocuments, ManifestId, ObjectKey, ReadOnlyStore, StoreError};
use serde_json::Value;

use super::keys::{self, DocumentKind, MergusEnvironment};
use super::schema::{MANIFEST, POINTER, matches};
use crate::failure::AdoptionFailure;

/// A publication read whole from the Mergus catalog, not yet adopted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// The identifier of its manifest.
    pub manifest_id: ManifestId,
    /// The catalog schema and state documents the manifest names.
    pub catalog: CatalogDocuments,
}

/// Reads the publication the pointer of `environment` names from `catalog`: the pointer, then
/// the whole manifest, checked against the Mergus manifest contract (schema v1), then the
/// catalog schema and state documents it names (SES-6.2). It only reads (SES-6.6).
///
/// # Errors
///
/// The [`AdoptionFailure`] of the first step that fails.
pub async fn read_publication<R: ReadOnlyStore + ?Sized>(
    catalog: &R,
    environment: &MergusEnvironment,
) -> Result<Publication, AdoptionFailure> {
    let pointer = keys::pointer(environment).ok_or(AdoptionFailure::PointerMissing)?;
    let pointer = read(catalog, &pointer, AdoptionFailure::PointerMissing).await?;
    let manifest_id = named_manifest(&pointer)?;
    let manifest = keys::manifest(&manifest_id).ok_or(AdoptionFailure::ManifestMissing)?;
    let manifest = read(catalog, &manifest, AdoptionFailure::ManifestMissing).await?;
    let (schema, state) = document_keys(&manifest, &manifest_id)?;
    let schema = read(catalog, &schema, AdoptionFailure::CatalogDocumentMissing).await?;
    let state = read(catalog, &state, AdoptionFailure::CatalogDocumentMissing).await?;
    Ok(Publication {
        manifest_id,
        catalog: CatalogDocuments::new(schema, state),
    })
}

/// The content at `key`, or `missing` when there is none.
async fn read<R: ReadOnlyStore + ?Sized>(
    catalog: &R,
    key: &ObjectKey,
    missing: AdoptionFailure,
) -> Result<Vec<u8>, AdoptionFailure> {
    match catalog.read(key).await {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(missing),
        Err(StoreError::Unavailable | StoreError::Full) => Err(AdoptionFailure::CatalogUnavailable),
    }
}

/// The manifest the pointer `bytes` names (MG-REQ-0253.4).
fn named_manifest(bytes: &[u8]) -> Result<ManifestId, AdoptionFailure> {
    let pointer: Value =
        serde_json::from_slice(bytes).map_err(|_| AdoptionFailure::PointerInvalid)?;
    if !matches(&pointer, &POINTER) {
        return Err(AdoptionFailure::PointerInvalid);
    }
    text(&pointer, &["manifest_id"])
        .and_then(ManifestId::new)
        .ok_or(AdoptionFailure::PointerInvalid)
}

/// The keys of the catalog schema and state documents the manifest `bytes` names, once the
/// manifest validates against schema v1 and is the manifest `named` (MG-REQ-0245.2,
/// MG-REQ-0245.4, MG-REQ-0253).
fn document_keys(
    bytes: &[u8],
    named: &ManifestId,
) -> Result<(ObjectKey, ObjectKey), AdoptionFailure> {
    let manifest: Value =
        serde_json::from_slice(bytes).map_err(|_| AdoptionFailure::ManifestInvalid)?;
    if !matches(&manifest, &MANIFEST) || text(&manifest, &["manifest_id"]) != Some(named.as_str()) {
        return Err(AdoptionFailure::ManifestInvalid);
    }
    let schema = document_key(&manifest, "schema_document_id", DocumentKind::Schema);
    let state = document_key(&manifest, "state_document_id", DocumentKind::State);
    schema.zip(state).ok_or(AdoptionFailure::ManifestInvalid)
}

/// The key of the document whose `document_id` is the member `member` of `manifest`.
fn document_key(manifest: &Value, member: &str, kind: DocumentKind) -> Option<ObjectKey> {
    let origin = text(manifest, &[member, "origin"])?;
    let snapshot = text(manifest, &[member, "snapshot"])?;
    keys::document(kind, origin, snapshot)
}

/// The string at the member path `path` of `value`.
fn text<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(value, |value, member| value.get(member))
        .and_then(Value::as_str)
}
