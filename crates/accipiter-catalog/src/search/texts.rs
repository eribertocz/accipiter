//! The texts of an element that a search reads (DIS-4.1, DIS-4.2b), in every language at once:
//! its label, its description, its synonyms, their translations and the texts of the `value` of
//! its `ai_context`. The reference is added with the element. No name of a member is a text, and
//! neither are `trust`, the tags of the languages nor the other members of `business`.

use accipiter_contracts::discover::{ElementKind, Place};
use accipiter_contracts::documents::catalog::{Dataset, Described, Metric};
use serde_json::Value;

use crate::comparison::{GatheredTexts, SearchedCatalog};
use crate::presentation::{DESCRIPTION, DISPLAY_NAME, translations};

/// The member that holds the synonyms, in `ai_context.value` for the original language (BIZ-1.2
/// of Menura) and in each translation (BIZ-2.4 of Menura).
const SYNONYMS: &str = "synonyms";

/// The elements of a catalog, ready to be searched.
pub(crate) fn searched_catalog(datasets: &[Dataset], metrics: &[Metric]) -> SearchedCatalog {
    let mut gathered = GatheredTexts::default();
    let mut add = |kind, element: &Described| {
        gathered.add(kind, element.reference.as_str(), texts(element));
    };
    for dataset in datasets {
        add(ElementKind::Dataset, &dataset.described);
        for field in dataset.fields.iter().flatten() {
            add(ElementKind::Field, &field.described);
        }
    }
    for metric in metrics {
        add(ElementKind::Metric, &metric.described);
    }
    gathered.finish()
}

/// The texts of `element`, each with its place.
fn texts(element: &Described) -> Vec<(Place, &str)> {
    let mut texts = Vec::new();
    let label = element.label.as_deref().map(|text| (Place::Name, text));
    texts.extend(label);
    let description = element.description.as_deref();
    texts.extend(description.map(|text| (Place::Description, text)));
    if let Some(context) = &element.ai_context {
        with_synonyms(&context.value, &mut texts);
    }
    let translations = translations(element).into_iter();
    for translation in translations.flat_map(serde_json::Map::values) {
        for (member, place) in [
            (DISPLAY_NAME, Place::Name),
            (DESCRIPTION, Place::Description),
            (SYNONYMS, Place::Synonym),
        ] {
            if let Some(value) = translation.get(member) {
                every_text(value, place, &mut texts);
            }
        }
    }
    texts
}

/// Adds the texts of `value`, that of an `ai_context`: those of its member `synonyms`, and the
/// others.
fn with_synonyms<'a>(value: &'a Value, texts: &mut Vec<(Place, &'a str)>) {
    let Value::Object(members) = value else {
        return every_text(value, Place::AiContext, texts);
    };
    for (name, member) in members {
        let place = if name == SYNONYMS {
            Place::Synonym
        } else {
            Place::AiContext
        };
        every_text(member, place, texts);
    }
}

/// Adds every text inside `value`, at any depth, as one of `place`.
fn every_text<'a>(value: &'a Value, place: Place, texts: &mut Vec<(Place, &'a str)>) {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(text) => texts.push((place, text)),
            Value::Array(items) => pending.extend(items),
            Value::Object(members) => pending.extend(members.values()),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}
