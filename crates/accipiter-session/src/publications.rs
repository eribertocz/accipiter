//! The publication a replica offers, replaced atomically when a new one is adopted (SES-6.2,
//! SES-6.5).

use std::sync::{Arc, PoisonError, RwLock};

use accipiter_ports::{
    AdoptedPublication, CurrentPublication, ManifestId, PublicationState, UtcTimestamp,
};

use crate::catalog::Publication;

/// What is offered at one moment: the state the request path reads and the publication it was
/// built from, always replaced together.
#[derive(Debug)]
struct Offer {
    state: PublicationState,
    publication: Option<Publication>,
}

/// The publication Accipiter offers. It is shared by the request path and the adoption, and
/// replaced whole: a reader sees the complete previous publication or the complete new one,
/// never a mix (SES-6.5).
#[derive(Debug)]
pub struct Publications {
    offer: RwLock<Arc<Offer>>,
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
    pub fn new() -> Self {
        Self {
            offer: RwLock::new(Arc::new(Offer {
                state: PublicationState::None,
                publication: None,
            })),
        }
    }

    /// Offers `publication`, adopted at `adopted_at`, in place of the one offered so far, in one
    /// step (SES-6.5).
    pub fn adopt(&self, publication: Publication, adopted_at: UtcTimestamp) {
        let state = PublicationState::Adopted(AdoptedPublication::new(
            publication.manifest_id.clone(),
            adopted_at,
            publication.catalog.clone(),
        ));
        let offer = Arc::new(Offer {
            state,
            publication: Some(publication),
        });
        *self.offer.write().unwrap_or_else(PoisonError::into_inner) = offer;
    }

    /// The offer of this moment.
    fn offer(&self) -> Arc<Offer> {
        Arc::clone(&self.offer.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// The publication offered, as it was read, with its tables and its rollback window: what
    /// the executors are given (EXD-4); `None` before any adoption.
    #[must_use]
    pub fn offered(&self) -> Option<Publication> {
        self.offer().publication.clone()
    }

    /// The publication offered, or none: what the request path reads (REC-5.3).
    #[must_use]
    pub fn state(&self) -> PublicationState {
        self.offer().state.clone()
    }

    /// The identifier of the manifest offered, if any.
    #[must_use]
    pub fn manifest_id(&self) -> Option<ManifestId> {
        self.offer()
            .publication
            .as_ref()
            .map(|publication| publication.manifest_id.clone())
    }
}

/// The request path reads the publication offered at the moment it pins it (REC-5.2).
impl CurrentPublication for Publications {
    fn current(&self) -> PublicationState {
        self.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_ports::CatalogDocuments;

    #[test]
    fn ses_6_2_an_adopted_publication_is_offered_whole() {
        let publications = Publications::new();
        assert_eq!(publications.current(), PublicationState::None);
        assert_eq!(publications.offered(), None);
        assert_eq!(publications.manifest_id(), None);
        let id = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap();
        let at = UtcTimestamp::from_unix_nanoseconds(7_000);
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
        let state = publications.current();
        let adopted = state.require().unwrap();
        assert_eq!(adopted.manifest_id(), &id);
        assert_eq!(adopted.adopted_at(), at);
        assert_eq!(adopted.catalog().state(), b"state");
        assert_eq!(publications.offered().unwrap().readable_until, at);
        assert_eq!(publications.manifest_id(), Some(id));
    }
}
