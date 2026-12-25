//! The data publication, as the components and the request path see it (SES-6.2, SES-6.6,
//! REC-5.3).
//!
//! `accipiter-session` adopts a publication; the request path reads the [`PublicationState`]:
//! without an adopted publication, a data request fails with `ACC_REC_NO_DATA_PUBLICATION`.
//! The list of adopted publications is looked up through [`AdoptedPublications`] (SES-4.1).

mod catalog;
mod listed;
mod manifest;
mod manifest_id;
mod personal;
mod table_name;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;

use crate::clock::UtcTimestamp;

pub use catalog::CatalogDocuments;
pub use listed::{AdoptedPublications, AdoptionEntry, AdoptionLookupError, ListedPublication};
pub use manifest::{
    PinKind, PublicationManifest, PublishedCatalog, PublishedTable, TableHealth, TablePin,
    TableVersion, fresh_seconds,
};
pub use manifest_id::ManifestId;
pub use personal::PersonalColumns;
pub use table_name::TableName;

/// A publication of Mergus that Accipiter adopted (SES-6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptedPublication {
    manifest_id: ManifestId,
    adopted_at: UtcTimestamp,
    catalog: CatalogDocuments,
    manifest: Option<Arc<PublicationManifest>>,
    personal_columns: Option<Arc<PersonalColumns>>,
}

impl AdoptedPublication {
    /// The publication of the manifest `manifest_id`, with its catalog documents `catalog`,
    /// adopted at `adopted_at`.
    #[must_use]
    pub const fn new(
        manifest_id: ManifestId,
        adopted_at: UtcTimestamp,
        catalog: CatalogDocuments,
    ) -> Self {
        Self {
            manifest_id,
            adopted_at,
            catalog,
            manifest: None,
            personal_columns: None,
        }
    }

    /// The same publication, with what its manifest states about it and its tables: what a
    /// request reads and its receipt states (RCP-2.3 to RCP-2.8, EXD-4). Without it, the
    /// publication serves only what reads its catalog documents, such as the model registry.
    #[must_use]
    pub fn with_manifest(mut self, manifest: PublicationManifest) -> Self {
        self.manifest = Some(Arc::new(manifest));
        self
    }

    /// The same publication, with the personal columns its manifest declares (MG-REQ-1037,
    /// AUD-4.5).
    #[must_use]
    pub fn with_personal_columns(mut self, columns: PersonalColumns) -> Self {
        self.personal_columns = Some(Arc::new(columns));
        self
    }

    /// The personal columns its manifest declares; `None` when they were not read, and then no
    /// column can be determined not to be personal (AUD-4.9).
    #[must_use]
    pub fn personal_columns(&self) -> Option<&PersonalColumns> {
        self.personal_columns.as_deref()
    }

    /// What its manifest states, when it was given.
    #[must_use]
    pub fn manifest(&self) -> Option<&PublicationManifest> {
        self.manifest.as_deref()
    }

    /// The identifier of its manifest.
    #[must_use]
    pub const fn manifest_id(&self) -> &ManifestId {
        &self.manifest_id
    }

    /// When it was adopted.
    #[must_use]
    pub const fn adopted_at(&self) -> UtcTimestamp {
        self.adopted_at
    }

    /// The catalog schema and state documents its manifest names, for Menura.
    #[must_use]
    pub const fn catalog(&self) -> &CatalogDocuments {
        &self.catalog
    }
}

/// Whether a publication is adopted: what the request path reads (REC-5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicationState {
    /// No publication is adopted: data requests fail with `ACC_REC_NO_DATA_PUBLICATION`
    /// (SES-6.2).
    None,
    /// This publication is adopted.
    Adopted(AdoptedPublication),
}

impl PublicationState {
    /// The adopted publication.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::RecNoDataPublication`] when none is adopted (REC-5.3).
    pub const fn require(&self) -> Result<&AdoptedPublication, ErrorCode> {
        match self {
            Self::None => Err(ErrorCode::RecNoDataPublication),
            Self::Adopted(publication) => Ok(publication),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn publication() -> AdoptedPublication {
        AdoptedPublication::new(
            ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
            UtcTimestamp::from_unix_nanoseconds(1_000),
            CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec()),
        )
    }

    #[test]
    fn rec_5_3_without_a_publication_a_data_request_has_no_data_publication() {
        let code = PublicationState::None.require().unwrap_err();
        assert_eq!(code.text(), "ACC_REC_NO_DATA_PUBLICATION");
        assert_eq!(code.message(), "No data publication is available.");
    }

    #[test]
    fn rec_5_3_an_adopted_publication_is_served() {
        let state = PublicationState::Adopted(publication());
        let adopted = state.require().unwrap();
        assert_eq!(
            adopted.manifest_id().as_str(),
            "4bf92f3577b34da6a3ce929d0e0e4736"
        );
        assert_eq!(
            adopted.adopted_at(),
            UtcTimestamp::from_unix_nanoseconds(1_000)
        );
        assert_eq!(adopted.catalog().schema(), b"{}");
    }
}
