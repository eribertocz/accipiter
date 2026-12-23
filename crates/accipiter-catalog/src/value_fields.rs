//! The fields searchable by value: which the configuration declares, which of them may be read,
//! and the alarm of those left out (DIS-9.1, DIS-9.2, DIS-9.2a).
//!
//! Each search asks [`ValueFields::readable`] about the model and the publication it is pinned
//! to, so a field leaves the search at once. The alarms follow the active model and the adopted
//! publication, and are raised in the background by [`ValueFields::advance`]: no search waits for
//! them.

mod alarm;
mod declared;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_ports::{
    ActiveModel, ActiveModelState, ActiveModels, AdoptedPublication, AuditTrail,
    CurrentPublication, FieldPrivacy, ManifestId, ModelVersion, PublicationState,
};

use alarm::ExcludedAlarm;
pub use declared::{DeclaredFields, InvalidFields};

/// What the check of the declared fields reads and writes.
pub struct ValueFieldServices {
    /// The active model.
    pub models: Arc<dyn ActiveModels>,
    /// The publication adopted.
    pub publication: Arc<dyn CurrentPublication>,
    /// Which fields are known not to be personal.
    pub privacy: Arc<dyn FieldPrivacy>,
    /// The audit log, where the alarms are recorded (OPS-5.7).
    pub audit: Arc<dyn AuditTrail>,
}

/// The fields the configuration declares, and why some are left out now.
pub struct ValueFields {
    declared: DeclaredFields,
    services: ValueFieldServices,
    left_out: Mutex<LeftOut>,
    alarm: ExcludedAlarm,
}

/// The declared fields left out over the active model and the adopted publication.
#[derive(Default)]
struct LeftOut {
    /// What the active model and the adopted publication were when they were checked last.
    checked: Option<(ModelVersion, ManifestId)>,
    /// Those that do not exist or are personal.
    unknown_or_personal: BTreeSet<String>,
    /// Those whose type is not `text`, as the last search that saw each one found: only the
    /// catalog of a user gives the type.
    not_text: BTreeSet<String>,
}

impl ValueFields {
    /// The fields `declared`, checked with `services`.
    #[must_use]
    pub fn new(declared: DeclaredFields, services: ValueFieldServices) -> Self {
        Self {
            declared,
            services,
            left_out: Mutex::default(),
            alarm: ExcludedAlarm::default(),
        }
    }

    /// The declared fields that exist in `model` and are not personal over `publication`, in the
    /// order of the configuration (DIS-9.2, DIS-9.4a). A search reads those of them that are in
    /// the catalog of its user with the type `text`.
    #[must_use]
    pub fn readable(&self, model: &ActiveModel, publication: &AdoptedPublication) -> Vec<&str> {
        let references = self.declared.references();
        let known = self
            .services
            .privacy
            .known_not_personal(model, publication, references);
        let fields = references.iter().zip(known);
        fields
            .filter_map(|(reference, known)| known.then_some(reference.as_str()))
            .collect()
    }

    /// Notes whether the type of `reference` is `text`, as a search over `model` and
    /// `publication` saw it in the catalog of its user. It counts only for the active model and
    /// the adopted publication: a session pinned to other ones raises no alarm.
    pub fn note_type(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
        reference: &str,
        is_text: bool,
    ) {
        let mut left_out = held(&self.left_out);
        let seen = (model.version(), publication.manifest_id());
        let checked = left_out.checked.as_ref();
        if checked.is_none_or(|(version, manifest_id)| (version, manifest_id) != seen) {
            return;
        }
        if is_text {
            left_out.not_text.remove(reference);
        } else if self.declared.contains(reference) {
            left_out.not_text.insert(reference.to_owned());
        }
    }

    /// Checks the declared fields when the active model or the adopted publication changed since
    /// the last call, and raises and closes the alarms (DIS-9.2a). The program calls it at start
    /// and every few seconds. Without a model or a publication there is nothing to check.
    pub async fn advance(&self) {
        if let Ok(ActiveModelState::Active(model)) = self.services.models.active_model().await
            && let PublicationState::Adopted(publication) = self.services.publication.current()
        {
            self.check(&model, &publication);
        }
        let excluded = held(&self.left_out).excluded();
        self.alarm.follow(&excluded, &*self.services.audit).await;
    }

    /// Checks the declared fields against `model` and `publication`, unless they were the last
    /// ones checked.
    fn check(&self, model: &ActiveModel, publication: &AdoptedPublication) {
        let pair = (model.version().clone(), publication.manifest_id().clone());
        if held(&self.left_out).checked.as_ref() == Some(&pair) {
            return;
        }
        let readable: BTreeSet<_> = self.readable(model, publication).into_iter().collect();
        let references = self.declared.references().iter();
        let unknown_or_personal = references
            .filter(|reference| !readable.contains(reference.as_str()))
            .cloned()
            .collect();
        let mut left_out = held(&self.left_out);
        left_out.unknown_or_personal = unknown_or_personal;
        left_out.checked = Some(pair);
    }
}

impl LeftOut {
    fn excluded(&self) -> BTreeSet<String> {
        self.unknown_or_personal
            .union(&self.not_text)
            .cloned()
            .collect()
    }
}

/// `value`, locked. No lock is held while the audit log is waited for.
fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
