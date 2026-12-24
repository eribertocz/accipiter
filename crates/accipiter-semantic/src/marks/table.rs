//! The table of marks of the active model and the adopted publication, recomputed when either
//! changes (AUD-4.10).

use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{
    ActiveModel, AdoptedPublication, FieldPrivacy, ManifestId, ModelVersion, PortFuture,
};

use super::PersonalDataMarks;
use crate::{LoadedModels, MAX_LOADED_MODELS};

/// Marks computed before, with the model and the publication they were computed for.
type Computed = (ModelVersion, ManifestId, Arc<PersonalDataMarks>);

/// The tables of marks, kept between requests: one for each model (its version, the hash of its
/// content) and publication, at most as many as models are kept loaded, so that a session pinned
/// to other ones does not make every request compute them again. Both are needed, because
/// `dependencies` does not depend on the catalog, so a change of the labels in Mergus is not
/// visible from the model (AUD-4.10).
#[derive(Debug, Default)]
pub struct MarkTable {
    /// The most recently used first.
    computed: Mutex<Vec<Computed>>,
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

    /// The marks of `model` over `publication`: those kept for the same model and the same
    /// publication, else computed now from the model's dependencies and the
    /// personal columns of the publication's manifest (AUD-4.5, AUD-4.10).
    pub fn marks(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
    ) -> Arc<PersonalDataMarks> {
        if let Some(marks) = self.kept(model, publication) {
            return marks;
        }
        let loaded = self.loaded.active(model, publication.catalog());
        let inputs = loaded.and_then(|loaded| loaded.inputs());
        let marks = Arc::new(PersonalDataMarks::of(
            inputs.as_deref(),
            publication.personal_columns(),
        ));
        let (version, manifest_id) = (model.version().clone(), publication.manifest_id().clone());
        let mut held = self.held();
        // Another request may have computed the same ones meanwhile.
        held.retain(|(of, over, _)| (of, over) != (&version, &manifest_id));
        held.truncate(MAX_LOADED_MODELS - 1);
        held.insert(0, (version, manifest_id, Arc::clone(&marks)));
        drop(held);
        marks
    }

    /// The marks kept for `model` over `publication`, now the most recently used.
    fn kept(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
    ) -> Option<Arc<PersonalDataMarks>> {
        let mut held = self.held();
        let position = held.iter().position(|(version, manifest_id, _)| {
            version == model.version() && manifest_id == publication.manifest_id()
        })?;
        let used = held.remove(position);
        let marks = Arc::clone(&used.2);
        held.insert(0, used);
        Some(marks)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Vec<Computed>> {
        self.computed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl FieldPrivacy for MarkTable {
    fn known_not_personal<'a>(
        &'a self,
        model: &'a ActiveModel,
        publication: &'a AdoptedPublication,
        references: &'a [String],
    ) -> PortFuture<'a, Vec<bool>> {
        Box::pin(async move {
            let marks = if let Some(marks) = self.kept(model, publication) {
                marks
            } else {
                // It stays loaded with its inputs, so what follows only reads them.
                let loaded = self.loaded.active_awaited(model, publication.catalog());
                if let Some(loaded) = loaded.await {
                    loaded.inputs_awaited().await;
                }
                self.marks(model, publication)
            };
            let known = |reference: &String| !marks.is_personal_field(reference);
            references.iter().map(known).collect()
        })
    }
}
