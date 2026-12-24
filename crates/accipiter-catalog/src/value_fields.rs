//! The fields searchable by value: which the configuration declares, which of them each search
//! reads, and the alarms of those left out (DIS-9.1 to DIS-9.3).
//!
//! Each search is checked against the model and the publication it is pinned to, so a field leaves
//! it at once. The alarms follow the active model and the adopted publication, and are raised in
//! the background by [`ValueFields::advance`]: no search waits for them.

mod alarm;
mod left_out;
mod too_large;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_contracts::codes::AlarmCode;
use accipiter_contracts::discover::DiscoverRejection;
use accipiter_ports::{
    ActiveModel, ActiveModelState, ActiveModels, AdoptedPublication, AuditTrail,
    CurrentPublication, DeclaredFields, DiscoverSettings, FieldPrivacy, FieldValueList, PortFuture,
    PublicationState, SearchedField, SearchedFields, SearchedValue, ValueSearchScope,
    ValueSearches,
};

use crate::comparison::{SearchLimits, ValueText};
use alarm::FieldAlarm;
use left_out::{Checked, LeftOut};
use too_large::TooLargeFields;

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
    limits: SearchLimits,
    /// The most distinct values of a searched field, `value_search_max_distinct`.
    max_distinct: u32,
    services: ValueFieldServices,
    left_out: Mutex<LeftOut>,
    too_large: TooLargeFields,
    excluded_alarm: FieldAlarm,
    too_large_alarm: FieldAlarm,
}

impl ValueFields {
    /// The fields that `settings` declares, with its limits, checked with `services`.
    #[must_use]
    pub fn new(settings: &DiscoverSettings, services: ValueFieldServices) -> Self {
        Self {
            declared: settings.value_search_fields.clone(),
            limits: SearchLimits::of(settings),
            max_distinct: settings.value_search_max_distinct,
            services,
            left_out: Mutex::default(),
            too_large: TooLargeFields::default(),
            excluded_alarm: FieldAlarm::new(AlarmCode::DisValueSearchFieldExcluded),
            too_large_alarm: FieldAlarm::new(AlarmCode::DisValueSearchFieldTooLarge),
        }
    }

    /// The declared fields, in the order of the configuration, each with whether it exists in
    /// `model` and is not personal over `publication` (DIS-9.2).
    async fn known(
        &self,
        model: &ActiveModel,
        publication: &AdoptedPublication,
    ) -> impl Iterator<Item = (&str, bool)> {
        let references = self.declared.references();
        let privacy = &self.services.privacy;
        let known = privacy
            .known_not_personal(model, publication, references)
            .await;
        references.iter().map(String::as_str).zip(known)
    }

    /// Checks the declared fields when the active model or the adopted publication changed since
    /// the last call, and raises and closes the alarms (DIS-9.2a, DIS-9.3). The program calls it
    /// at start and every few seconds. Without a model or a publication there is nothing to
    /// check.
    pub async fn advance(&self) {
        if let Ok(ActiveModelState::Active(model)) = self.services.models.active_model().await
            && let PublicationState::Adopted(publication) = self.services.publication.current()
        {
            self.check(&model, &publication).await;
        }
        let (excluded, too_large) = {
            let left_out = held(&self.left_out);
            (left_out.excluded(), left_out.too_large())
        };
        let audit = &*self.services.audit;
        self.excluded_alarm.follow(&excluded, audit).await;
        self.too_large_alarm.follow(&too_large, audit).await;
    }

    /// Checks the declared fields against `model` and `publication`, unless they were the last
    /// ones checked.
    async fn check(&self, model: &ActiveModel, publication: &AdoptedPublication) {
        let checked = Checked::new(model, publication);
        if held(&self.left_out).is_checked(&checked) {
            return;
        }
        let known = self.known(model, publication).await;
        let unknown_or_personal: BTreeSet<String> = known
            .filter(|(_, known)| !known)
            .map(|(reference, _)| reference.to_owned())
            .collect();
        held(&self.left_out).check(checked, unknown_or_personal);
    }

    /// What a search over `scope` covers. A list has room for the null and for one value more than
    /// the maximum, so that a list tells whether its field has too many (DIS-9.4a).
    async fn fields_of(&self, scope: &ValueSearchScope<'_>) -> SearchedFields {
        let limit = self.max_distinct.saturating_add(2);
        let checked = Checked::new(scope.model, scope.publication);
        let mut searched = SearchedFields::default();
        for (reference, known) in self.known(scope.model, scope.publication).await {
            let Some(list) = scope.catalog.value_list(reference, limit) else {
                continue;
            };
            searched.cost += 1;
            let is_text = list != FieldValueList::OtherType;
            held(&self.left_out).note_type(&checked, reference, is_text);
            if known {
                let field = self.searched(scope, reference, list);
                searched.fields.extend(field);
            }
        }
        searched
    }

    /// What the search of the field `reference`, whose list is `list`, does over `scope`; `None`
    /// when it is not searched.
    fn searched(
        &self,
        scope: &ValueSearchScope<'_>,
        reference: &str,
        list: FieldValueList,
    ) -> Option<SearchedField> {
        let FieldValueList::Text { dataset, question } = list else {
            return None;
        };
        let reference = reference.to_owned();
        Some(if self.too_large.hold(scope, &reference) {
            // The active model and the adopted publication may be these only since it was
            // remembered, or again: the alarm follows what each search finds.
            self.note_size(scope, &reference, false);
            SearchedField::TooLarge { reference }
        } else {
            SearchedField::Read {
                reference,
                dataset,
                question,
            }
        })
    }

    /// Notes, for the alarm, whether the list of `reference` over `scope` was `admitted`.
    fn note_size(&self, scope: &ValueSearchScope<'_>, reference: &str, admitted: bool) {
        let checked = Checked::new(scope.model, scope.publication);
        held(&self.left_out).note_size(checked, reference, admitted);
    }
}

impl ValueSearches for ValueFields {
    fn text(&self, text: &str) -> Result<Arc<dyn SearchedValue>, DiscoverRejection> {
        Ok(Arc::new(ValueText::new(text, self.limits)?))
    }

    fn fields<'a>(&'a self, scope: &'a ValueSearchScope<'a>) -> PortFuture<'a, SearchedFields> {
        Box::pin(self.fields_of(scope))
    }

    fn admits(&self, scope: &ValueSearchScope<'_>, reference: &str, values: usize) -> bool {
        let admitted = u32::try_from(values).is_ok_and(|values| values <= self.max_distinct);
        if !admitted {
            self.too_large.remember(scope, reference);
        }
        self.note_size(scope, reference, admitted);
        admitted
    }
}

/// `value`, locked. No lock is held while the audit log is waited for.
fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
