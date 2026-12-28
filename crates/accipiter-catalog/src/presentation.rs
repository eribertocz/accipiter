//! The elements of a catalog in one language (DIS-10.2a): a text with a translation is replaced
//! by it; one without stays in the original, and its element says so. References, `business` and
//! `ai_context` never change.

use accipiter_contracts::NonEmptyText;
use accipiter_contracts::documents::catalog::{Dataset, DatasetField, Described, Metric};
use serde_json::{Map, Value};

use crate::language::is_original;

/// The members of `business.translations.<tag>` that give the texts of an element (BIZ-2 of
/// Menura).
pub(crate) const DISPLAY_NAME: &str = "display_name";
pub(crate) const DESCRIPTION: &str = "description";

/// The language of the texts of an answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Presentation<'a> {
    /// The tag of a translation, or `und`.
    pub(crate) language: &'a NonEmptyText,
    /// The mark of an element that keeps an original text.
    pub(crate) original: &'a NonEmptyText,
}

impl Presentation<'_> {
    fn described(&self, element: &Described) -> Described {
        let mut presented = element.clone();
        self.translate(element, &mut presented);
        presented
    }

    /// Puts the translations of `element` in `presented`, which has texts of it, and the mark if
    /// one of them stays in the original.
    fn translate(&self, element: &Described, presented: &mut Described) {
        if is_original(self.language.as_str()) {
            return;
        }
        let translation = translations(element)
            .and_then(|translations| translations.get(self.language.as_str())?.as_object());
        let text = |name: &str| Some(translation?.get(name)?.as_str()?.to_owned());
        let (label, description) = (text(DISPLAY_NAME), text(DESCRIPTION));
        let label_stays = presented.label.is_some() && label.is_none();
        let description_stays = presented.description.is_some() && description.is_none();
        if label_stays || description_stays {
            presented.language = Some(self.original.clone());
        }
        presented.label = label.or_else(|| presented.label.take());
        presented.description = description.or_else(|| presented.description.take());
    }

    pub(crate) fn field(&self, field: &DatasetField) -> DatasetField {
        DatasetField {
            described: self.described(&field.described),
            logical_type: field.logical_type.clone(),
            personal: field.personal,
            is_time: field.is_time,
            grains: field.grains.clone(),
            additional: Map::new(),
        }
    }

    pub(crate) fn dataset(&self, dataset: &Dataset) -> Dataset {
        let fields = dataset.fields.as_ref();
        Dataset {
            described: self.described(&dataset.described),
            fields: fields.map(|fields| fields.iter().map(|field| self.field(field)).collect()),
            additional: Map::new(),
        }
    }

    pub(crate) fn metric(&self, metric: &Metric) -> Metric {
        Metric {
            described: self.described(&metric.described),
            logical_type: metric.logical_type.clone(),
            personal: metric.personal,
            kind: metric.kind,
            reachable_datasets: metric.reachable_datasets.clone(),
            additional: Map::new(),
        }
    }

    /// `dataset` without its detail (DIS-2.4a).
    pub(crate) fn listed_dataset(&self, dataset: &Dataset) -> Dataset {
        Dataset {
            described: self.listed(&dataset.described),
            fields: None,
            additional: Map::new(),
        }
    }

    /// `metric` without its detail (DIS-2.4a).
    pub(crate) fn listed_metric(&self, metric: &Metric) -> Metric {
        Metric {
            described: self.listed(&metric.described),
            logical_type: None,
            personal: None,
            kind: metric.kind,
            reachable_datasets: None,
            additional: Map::new(),
        }
    }

    /// The reference, the `id` and the label of `element`. The list has no description, so only
    /// the label can bring the mark.
    fn listed(&self, element: &Described) -> Described {
        let mut listed = names(element);
        self.translate(element, &mut listed);
        listed.description = None;
        listed
    }

    /// The reference, the `id`, the label and the description of `element`.
    pub(crate) fn named(&self, element: &Described) -> Described {
        let mut named = names(element);
        named.description.clone_from(&element.description);
        self.translate(element, &mut named);
        named
    }
}

/// The reference, the `id` and the label of `element`, in the original language.
fn names(element: &Described) -> Described {
    Described {
        reference: element.reference.clone(),
        id: element.id.clone(),
        label: element.label.clone(),
        description: None,
        language: None,
        ai_context: None,
        business: None,
    }
}

/// The translations of `element`, by their tags.
pub(crate) fn translations(element: &Described) -> Option<&Map<String, Value>> {
    element.business.as_ref()?.get("translations")?.as_object()
}
