//! The table of marks of the active model and the adopted publication, recomputed when either
//! changes (AUD-4.10).

use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{ActiveModel, AdoptedPublication, ManifestId, ModelVersion};

use super::PersonalDataMarks;
use crate::LoadedModels;

/// The marks computed last, with the model and the publication they were computed for.
type Computed = (ModelVersion, ManifestId, Arc<PersonalDataMarks>);

/// The table of marks, kept between requests. It is recomputed when the active model changes
/// (its version, the hash of its content) or when another publication is adopted: both are
/// needed, because `dependencies` does not depend on the catalog, so a change of the labels in
/// Mergus is not visible from the model (AUD-4.10).
#[derive(Debug, Default)]
pub struct MarkTable {
    computed: Mutex<Option<Computed>>,
    loaded: Arc<LoadedModels>,
}

impl MarkTable {
    /// An empty table: the first call computes it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty table that reads the model from the models `loaded`.
    #[must_use]
    pub fn sharing(loaded: Arc<LoadedModels>) -> Self {
        Self {
            computed: Mutex::default(),
            loaded,
        }
    }

    /// The marks of `model` over `publication`: those computed last when they are for the same
    /// model and the same publication, else computed now from the model's dependencies and the
    /// personal columns of the publication's manifest (AUD-4.5, AUD-4.10).
    pub fn marks(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
    ) -> Arc<PersonalDataMarks> {
        if let Some((version, manifest_id, marks)) = self.held().as_ref()
            && version == model.version()
            && manifest_id == publication.manifest_id()
        {
            return Arc::clone(marks);
        }
        let loaded = self.loaded.active(model, publication.catalog());
        let inputs = loaded.and_then(|loaded| loaded.inputs());
        let marks = Arc::new(PersonalDataMarks::of(
            inputs.as_deref(),
            publication.personal_columns(),
        ));
        *self.held() = Some((
            model.version().clone(),
            publication.manifest_id().clone(),
            Arc::clone(&marks),
        ));
        marks
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Computed>> {
        self.computed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
