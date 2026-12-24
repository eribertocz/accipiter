//! Reading a publication from the Mergus catalog: the pointer, the manifest it names, checked
//! against its contract, and the catalog documents the manifest names (SES-6.2, SES-6.6). The
//! personal columns of its tables are kept for the masking of the audit log (AUD-4.5).

use accipiter_contracts::Timestamp;
use accipiter_ports::{
    AdoptedPublication, CatalogDocuments, ManifestId, ObjectKey, PersonalColumns,
    PublicationManifest, PublishedTable, ReadOnlyStore, StoreError, UtcTimestamp,
};
use serde_json::Value;

use super::keys::{self, DocumentKind, MergusEnvironment};
use super::schema::{MANIFEST, POINTER, matches};
use super::tables::{personal_columns, readable_until, tables};
use crate::failure::AdoptionFailure;

/// A publication read whole from the Mergus catalog, not yet adopted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    /// The identifier of its manifest.
    pub manifest_id: ManifestId,
    /// The catalog schema and state documents the manifest names.
    pub catalog: CatalogDocuments,
    /// `published_at`: when Mergus published it, which a receipt states (RCP-2.3).
    pub published_at: Timestamp,
    /// `readable_until`: the end of its rollback window (MG-REQ-0255, EXD-4.7).
    pub readable_until: UtcTimestamp,
    /// Its tables, as the manifest states them (MG-REQ-0253, EXD-4).
    pub tables: Vec<PublishedTable>,
    /// The personal columns its tables declare in their member `pii` (MG-REQ-1037, AUD-4.5).
    pub personal_columns: PersonalColumns,
}

impl Publication {
    /// Whether a table of its manifest is a live table (SES-5.1, SES-8.1).
    #[must_use]
    pub fn has_live_tables(&self) -> bool {
        self.tables.iter().any(PublishedTable::is_live_table)
    }

    /// What its manifest states, as a request and its receipt read it (RCP-2.3 to RCP-2.8).
    #[must_use]
    pub fn manifest(&self) -> PublicationManifest {
        PublicationManifest {
            published_at: self.published_at.clone(),
            readable_until: self.readable_until,
            tables: self.tables.clone(),
        }
    }

    /// The publication as a request pins it, adopted at `adopted_at`, with its manifest facts.
    #[must_use]
    pub fn adopted(&self, adopted_at: UtcTimestamp) -> AdoptedPublication {
        AdoptedPublication::new(self.manifest_id.clone(), adopted_at, self.catalog.clone())
            .with_manifest(self.manifest())
            .with_personal_columns(self.personal_columns.clone())
    }
}

/// What the request path reads of a manifest checked against schema v1.
struct ManifestContents {
    schema: ObjectKey,
    state: ObjectKey,
    published_at: Timestamp,
    readable_until: UtcTimestamp,
    tables: Vec<PublishedTable>,
    personal_columns: PersonalColumns,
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
    let manifest_id = read_pointer(catalog, environment).await?;
    read_manifest(catalog, &manifest_id).await
}

/// The manifest the pointer of `environment` names in `catalog` (SES-6.1, MG-REQ-0253.4).
///
/// # Errors
///
/// [`AdoptionFailure::CatalogUnavailable`], [`AdoptionFailure::PointerMissing`] or
/// [`AdoptionFailure::PointerInvalid`].
pub async fn read_pointer<R: ReadOnlyStore + ?Sized>(
    catalog: &R,
    environment: &MergusEnvironment,
) -> Result<ManifestId, AdoptionFailure> {
    let pointer = keys::pointer(environment).ok_or(AdoptionFailure::PointerMissing)?;
    let pointer = read(catalog, &pointer, AdoptionFailure::PointerMissing).await?;
    named_manifest(&pointer)
}

/// Reads the publication of the manifest `manifest_id` from `catalog`: the whole manifest,
/// checked against the Mergus manifest contract (schema v1), then the catalog schema and state
/// documents it names (SES-6.2). Mergus never deletes them (MG-REQ-0257), so a publication
/// adopted earlier is read again this way (SES-6.6).
///
/// # Errors
///
/// The [`AdoptionFailure`] of the first step that fails.
pub async fn read_manifest<R: ReadOnlyStore + ?Sized>(
    catalog: &R,
    manifest_id: &ManifestId,
) -> Result<Publication, AdoptionFailure> {
    let manifest = keys::manifest(manifest_id).ok_or(AdoptionFailure::ManifestMissing)?;
    let manifest = read(catalog, &manifest, AdoptionFailure::ManifestMissing).await?;
    let contents = manifest_contents(&manifest, manifest_id)?;
    let schema = read(
        catalog,
        &contents.schema,
        AdoptionFailure::CatalogDocumentMissing,
    )
    .await?;
    let state = read(
        catalog,
        &contents.state,
        AdoptionFailure::CatalogDocumentMissing,
    )
    .await?;
    Ok(Publication {
        manifest_id: manifest_id.clone(),
        catalog: CatalogDocuments::new(schema, state),
        published_at: contents.published_at,
        readable_until: contents.readable_until,
        tables: contents.tables,
        personal_columns: contents.personal_columns,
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

/// The keys of the catalog schema and state documents the manifest `bytes` names, the end of
/// its rollback window and its tables, once the manifest validates against schema v1 and is the
/// manifest `named` (MG-REQ-0245.2, MG-REQ-0245.4, MG-REQ-0253, MG-REQ-0255), with its
/// `published_at`.
fn manifest_contents(
    bytes: &[u8],
    named: &ManifestId,
) -> Result<ManifestContents, AdoptionFailure> {
    let manifest = checked_manifest(bytes, named).ok_or(AdoptionFailure::ManifestInvalid)?;
    let schema = document_key(&manifest, "schema_document_id", DocumentKind::Schema);
    let state = document_key(&manifest, "state_document_id", DocumentKind::State);
    let invalid = || AdoptionFailure::ManifestInvalid;
    Ok(ManifestContents {
        schema: schema.ok_or_else(invalid)?,
        state: state.ok_or_else(invalid)?,
        published_at: text(&manifest, &["published_at"])
            .and_then(|text| Timestamp::try_from(text.to_owned()).ok())
            .ok_or_else(invalid)?,
        readable_until: readable_until(&manifest).ok_or_else(invalid)?,
        tables: tables(&manifest).ok_or_else(invalid)?,
        personal_columns: personal_columns(&manifest).ok_or_else(invalid)?,
    })
}

/// The manifest `bytes`, once it validates against schema v1 and is the manifest `named`.
pub(super) fn checked_manifest(bytes: &[u8], named: &ManifestId) -> Option<Value> {
    let manifest: Value = serde_json::from_slice(bytes).ok()?;
    let is_named = text(&manifest, &["manifest_id"]) == Some(named.as_str());
    (is_named && matches(&manifest, &MANIFEST)).then_some(manifest)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_4_10_an_adopted_publication_carries_the_personal_columns_of_its_manifest() {
        let mut columns = PersonalColumns::new();
        columns.add_table("gold.orders", ["email".to_owned()]);
        let publication = Publication {
            manifest_id: ManifestId::new("00f067aa0ba902b7a3ce929d0e0e4736").unwrap(),
            catalog: CatalogDocuments::new(b"schema".to_vec(), b"state".to_vec()),
            published_at: Timestamp::try_from("2026-11-29T12:00:00.000Z".to_owned()).unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(0),
            tables: Vec::new(),
            personal_columns: columns.clone(),
        };
        let adopted = publication.adopted(UtcTimestamp::from_unix_nanoseconds(7));
        assert_eq!(adopted.personal_columns(), Some(&columns));
    }
}
