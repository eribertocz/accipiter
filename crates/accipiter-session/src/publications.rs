//! The adopted publication and the list of the publications adopted, and when (SES-6.2,
//! SES-6.6).

use accipiter_ports::{AdoptedPublication, ManifestId, PublicationState, UtcTimestamp};

use crate::catalog::Publication;

/// One adoption: which manifest, and when (SES-6.6). The manifest itself is not copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adoption {
    /// The identifier of the adopted manifest.
    pub manifest_id: ManifestId,
    /// When it was adopted.
    pub adopted_at: UtcTimestamp,
}

/// The publication Accipiter offers, and the list of those it adopted.
#[derive(Debug, Clone)]
pub struct Publications {
    state: PublicationState,
    offered: Option<Publication>,
    adoptions: Vec<Adoption>,
}

impl Default for Publications {
    fn default() -> Self {
        Self::new()
    }
}

impl Publications {
    /// No publication adopted yet: data requests receive `ACC_REC_NO_DATA_PUBLICATION`
    /// (SES-6.2, REC-5.3).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: PublicationState::None,
            offered: None,
            adoptions: Vec::new(),
        }
    }

    /// Adopts `publication` at `adopted_at`: it becomes the publication offered, and the
    /// adoption is added to the list (SES-6.6).
    pub fn adopt(&mut self, publication: Publication, adopted_at: UtcTimestamp) {
        self.adoptions.push(Adoption {
            manifest_id: publication.manifest_id.clone(),
            adopted_at,
        });
        self.state = PublicationState::Adopted(AdoptedPublication::new(
            publication.manifest_id.clone(),
            adopted_at,
            publication.catalog.clone(),
        ));
        self.offered = Some(publication);
    }

    /// The publication offered, as it was read, with its tables and its rollback window: what
    /// the executors are given (EXD-4); `None` before any adoption.
    #[must_use]
    pub const fn offered(&self) -> Option<&Publication> {
        self.offered.as_ref()
    }

    /// The publication offered, or none: what the request path reads (REC-5.3).
    #[must_use]
    pub const fn state(&self) -> &PublicationState {
        &self.state
    }

    /// The publications adopted, in the order of their adoption, each with its time (SES-6.6).
    #[must_use]
    pub fn adoptions(&self) -> &[Adoption] {
        &self.adoptions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_ports::CatalogDocuments;

    #[test]
    fn ses_6_6_the_list_of_adopted_publications_keeps_each_one_and_when() {
        let mut publications = Publications::new();
        assert_eq!(publications.state(), &PublicationState::None);
        assert_eq!(publications.adoptions(), []);
        let id = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap();
        let at = UtcTimestamp::from_unix_nanoseconds(7);
        publications.adopt(
            Publication {
                manifest_id: id.clone(),
                catalog: CatalogDocuments::new(b"schema".to_vec(), b"state".to_vec()),
                published_at: accipiter_contracts::Timestamp::try_from(
                    "2026-11-28T06:00:00Z".to_owned(),
                )
                .unwrap(),
                readable_until: at,
                tables: Vec::new(),
            },
            at,
        );
        assert_eq!(
            publications.adoptions(),
            &[Adoption {
                manifest_id: id.clone(),
                adopted_at: at
            }]
        );
        let adopted = publications.state().require().unwrap();
        assert_eq!(adopted.manifest_id(), &id);
        assert_eq!(adopted.adopted_at(), at);
        assert_eq!(adopted.catalog().state(), b"state");
        assert_eq!(publications.offered().unwrap().readable_until, at);
    }
}
