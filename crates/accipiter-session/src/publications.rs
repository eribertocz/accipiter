//! The publication a replica offers, replaced atomically when a new one is adopted (SES-6.2,
//! SES-6.5).

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};

use accipiter_ports::{CurrentPublication, ManifestId, PublicationState, UtcTimestamp};

use crate::catalog::Publication;

/// What is offered at one moment: the state the request path reads and the publication it was
/// built from, always replaced together.
#[derive(Debug)]
struct Offer {
    state: PublicationState,
    publication: Option<Publication>,
}

impl Offer {
    /// Nothing is offered.
    const NOTHING: Self = Self {
        state: PublicationState::None,
        publication: None,
    };
}

/// What a replica knows of the publications, all of it changed in one step.
#[derive(Debug)]
struct Known {
    offer: Arc<Offer>,
    /// The last publication offered, withdrawn or not.
    last: Option<ManifestId>,
    /// The publications with a marker, by the last complete listing (SES-6.8).
    marked: HashSet<ManifestId>,
}

/// The publication Accipiter offers. It is shared by the request path and the adoption, and
/// replaced whole: a reader sees the complete previous publication or the complete new one,
/// never a mix (SES-6.5). A publication with the marker of a withdrawn one is never offered
/// (SES-6.8).
#[derive(Debug)]
pub struct Publications {
    known: RwLock<Known>,
    /// What a test does right after the next read of what is offered.
    #[cfg(test)]
    pub(crate) after_next_read: std::sync::Mutex<Option<fn(&Self)>>,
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
            known: RwLock::new(Known {
                offer: Arc::new(Offer::NOTHING),
                last: None,
                marked: HashSet::new(),
            }),
            #[cfg(test)]
            after_next_read: std::sync::Mutex::default(),
        }
    }

    /// Offers `publication`, adopted at `adopted_at`, in place of the one offered so far, in one
    /// step (SES-6.5). One with a marker changes nothing (SES-6.8).
    pub fn adopt(&self, publication: Publication, adopted_at: UtcTimestamp) {
        let state = PublicationState::Adopted(publication.adopted(adopted_at));
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if known.marked.contains(&publication.manifest_id) {
            return;
        }
        known.last = Some(publication.manifest_id.clone());
        known.offer = Arc::new(Offer {
            state,
            publication: Some(publication),
        });
    }

    /// Takes note that `marked` are the publications with a marker, all of them, and stops
    /// offering the one offered if it is one of them (SES-6.8).
    pub fn withdraw(&self, marked: &[ManifestId]) {
        let marked: HashSet<ManifestId> = marked.iter().cloned().collect();
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        let offered = known.offer.publication.as_ref();
        if offered.is_some_and(|offered| marked.contains(&offered.manifest_id)) {
            known.offer = Arc::new(Offer::NOTHING);
        }
        known.marked = marked;
    }

    /// Whether the last publication offered has a marker, and no other was adopted since
    /// (SES-6.8).
    #[must_use]
    pub fn lost_its_offer(&self) -> bool {
        let known = self.known();
        (known.last.as_ref()).is_some_and(|last| known.marked.contains(last))
    }

    fn known(&self) -> RwLockReadGuard<'_, Known> {
        self.known.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// The offer of this moment.
    fn offer(&self) -> Arc<Offer> {
        let offer = Arc::clone(&self.known().offer);
        #[cfg(test)]
        if let Some(then) = self.after_next_read.lock().unwrap().take() {
            then(self);
        }
        offer
    }

    /// The publication offered, as it was read, with its tables and its rollback window: what
    /// the executors are given (EXD-4); `None` when none is.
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

    fn is_withdrawn(&self, manifest_id: &ManifestId) -> bool {
        self.known().marked.contains(manifest_id)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use accipiter_ports::CatalogDocuments;

    /// A publication named by 32 times `digit`.
    pub(crate) fn publication(digit: char) -> Publication {
        Publication {
            manifest_id: ManifestId::new(&digit.to_string().repeat(32)).unwrap(),
            catalog: CatalogDocuments::new(b"schema".to_vec(), b"state".to_vec()),
            published_at: "2026-11-28T06:00:00Z".to_owned().try_into().unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(7_000),
            tables: Vec::new(),
            personal_columns: accipiter_ports::PersonalColumns::new(),
        }
    }

    #[test]
    fn ses_6_8_the_one_offered_stops_being_offered_with_its_marker() {
        let publications = Publications::new();
        let at = UtcTimestamp::from_unix_nanoseconds(7_000);
        let [first, second] = ['a', 'b'].map(publication);
        let ids = [first.manifest_id.clone(), second.manifest_id.clone()];
        publications.adopt(first.clone(), at);
        publications.withdraw(&ids[1..]);
        assert_eq!(publications.manifest_id().as_ref(), Some(&ids[0]));
        assert!(!publications.lost_its_offer());
        publications.adopt(second.clone(), at);
        assert_eq!(publications.manifest_id().as_ref(), Some(&ids[0]));
        publications.withdraw(&ids[..1]);
        assert_eq!(publications.current(), PublicationState::None);
        assert_eq!(publications.offered(), None);
        assert!(publications.lost_its_offer());
        assert!(publications.is_withdrawn(&ids[0]) && !publications.is_withdrawn(&ids[1]));
        publications.adopt(second, at);
        assert_eq!(publications.manifest_id().as_ref(), Some(&ids[1]));
        assert!(!publications.lost_its_offer());
        // A marker that Mergus takes back.
        publications.withdraw(&[]);
        publications.adopt(first, at);
        assert_eq!(publications.manifest_id().as_ref(), Some(&ids[0]));
    }

    #[test]
    fn ses_6_2_an_adopted_publication_is_offered_whole() {
        let publications = Publications::new();
        assert_eq!(publications.current(), PublicationState::None);
        assert_eq!(publications.offered(), None);
        assert_eq!(publications.manifest_id(), None);
        let offered = publication('4');
        let id = offered.manifest_id.clone();
        let at = UtcTimestamp::from_unix_nanoseconds(7_000);
        publications.adopt(offered, at);
        let state = publications.current();
        let adopted = state.require().unwrap();
        assert_eq!(adopted.manifest_id(), &id);
        assert_eq!(adopted.adopted_at(), at);
        assert_eq!(adopted.catalog().state(), b"state");
        assert_eq!(publications.offered().unwrap().readable_until, at);
        assert_eq!(publications.manifest_id(), Some(id));
    }
}
