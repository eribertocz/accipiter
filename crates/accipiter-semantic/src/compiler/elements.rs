//! The element of the model that each column of a plan shows (RCP-2.6a, AUD-3.1b): in the
//! wide-table form, the one the request names; in the SQL form, the one that accounts for
//! everything the column reads, from the `lineage` of the plan and the `dependencies` of the
//! model. The alias of a column never decides it.

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::CompileFailure;
use menura_core::{CompiledPlanDocument, ModelDescriptionDocument};
use serde_json::{Map, Value};

use super::names::normalized_parts;
use crate::inputs::{LoadedModel, ModelInputs};

/// The prefix of a field in `model_inputs` and in the `object` of `dependencies` (PLN-4.4).
const FIELD: &str = "field:";
/// The prefix of a metric in `model_inputs` and in the `object` of `dependencies` (PLN-4.4).
const METRIC: &str = "metric:";

/// What an element of the model is, which decides the list of `asked` that names it, whatever the
/// role of its column: Menura gives the role of a dimension to a metric read through a nested
/// query (AUD-3.1b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ElementKind {
    /// A field.
    Field,
    /// A metric.
    Metric,
}

/// The element a column shows: its reference as `describe` writes it, and its meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Element {
    /// Whether it is a field or a metric.
    pub(super) kind: ElementKind,
    /// The reference.
    pub(super) reference: String,
    /// The declared label; empty when there is none or it is not known to be the column's.
    pub(super) label: String,
    /// The declared description; empty as the label.
    pub(super) description: String,
}

impl Element {
    fn new(
        kind: ElementKind,
        reference: &str,
        label: Option<&String>,
        description: Option<&String>,
    ) -> Self {
        Self {
            kind,
            reference: reference.to_owned(),
            label: label.cloned().unwrap_or_default(),
            description: description.cloned().unwrap_or_default(),
        }
    }

    fn without_meaning(kind: ElementKind, reference: &str) -> Self {
        Self::new(kind, reference, None, None)
    }
}

/// The element of each column of `plan`, in the order of the result; `None` for a column with
/// no element, a rank and the column of `grouping_sets` included. `described` is what the user can
/// see of the model.
pub(super) fn elements(
    plan: &CompiledPlanDocument,
    question: &RequestForm,
    model: &LoadedModel,
    described: &ModelDescriptionDocument,
) -> Result<Vec<Option<Element>>, CompileFailure> {
    match question {
        RequestForm::Query(query) => {
            let mut named = named_elements(query, described);
            named.resize(plan.result_schema.len(), None);
            Ok(named)
        }
        RequestForm::Sql(_) => {
            let model = model.inputs().ok_or(CompileFailure::Internal)?;
            Ok(plan
                .lineage
                .iter()
                .map(|entry| {
                    let object = covering_object(&entry.model_inputs, &model)?;
                    // A column of the SQL form may be an expression over the element, so the
                    // meaning of the element is not said of it (RCP-2.6a).
                    described_element(object, described)
                })
                .collect())
        }
    }
}

/// The elements that `query` names: its dimensions, then its metrics, which are the first
/// columns of the result, in that order (Menura E1-5); the column of `grouping_sets` and the ranks
/// follow them (Menura SQG-9.3).
fn named_elements(
    query: &Map<String, Value>,
    described: &ModelDescriptionDocument,
) -> Vec<Option<Element>> {
    let dimensions = references(query, "dimensions", "field")
        .map(|reference| Some(field_element(&normalized_parts(reference?)?, described)));
    let metrics = references(query, "metrics", "metric")
        .map(|reference| Some(metric_element(&normalized_parts(reference?)?, described)));
    dimensions.chain(metrics).collect()
}

/// The references of the list `list` of `query`: each item is a reference, or an object that
/// holds it in `member` (Menura QRY-3).
fn references<'a>(
    query: &'a Map<String, Value>,
    list: &str,
    member: &'a str,
) -> impl Iterator<Item = Option<&'a str>> {
    query
        .get(list)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(move |item| item.as_str().or_else(|| item.get(member)?.as_str()))
}

/// The one object among `inputs` that accounts for all of them. A column that reads metrics is
/// the metric that itself reads all the other metrics and every field: an ordinary aggregate, a
/// nested query or `HAVING` can put beside a metric a field that it does not read (Menura
/// SQN-4.2, SQN-7.5). One that reads no metric is the only field it reads, since a field never
/// reads another field (Menura E0D-3). The relationships of a join (SQJ-6.2) are not read by the
/// column, so they never decide.
fn covering_object<'a>(inputs: &'a [String], model: &ModelInputs) -> Option<&'a str> {
    let elements = || {
        let inputs = inputs.iter().map(String::as_str);
        inputs.filter(|input| input.starts_with(FIELD) || input.starts_with(METRIC))
    };
    let mut metrics = elements().filter(|input| input.starts_with(METRIC));
    if metrics.clone().next().is_none() {
        let mut fields = elements();
        return fields.next().filter(|_| fields.next().is_none());
    }
    metrics.find(|candidate| {
        let read = model.metric_elements.get(*candidate);
        read.is_some_and(|read| elements().all(|other| other == *candidate || read.contains(other)))
    })
}

/// The element in `described` of `object`, a `field:` or a `metric:` of the plan, without its
/// meaning; `None` when the user cannot see such an element.
fn described_element(object: &str, described: &ModelDescriptionDocument) -> Option<Element> {
    let (mut fields, mut metrics) = (
        described.datasets.iter().flat_map(|listed| &listed.fields),
        described.metrics.iter(),
    );
    if let Some(name) = object.strip_prefix(METRIC) {
        let metric = metrics.find(|metric| metric.reference == name)?;
        return Some(Element::without_meaning(
            ElementKind::Metric,
            &metric.reference,
        ));
    }
    let name = object.strip_prefix(FIELD)?;
    let field = fields.find(|field| field.reference == name)?;
    Some(Element::without_meaning(
        ElementKind::Field,
        &field.reference,
    ))
}

/// The field whose dataset and name are `parts`, with its meaning in `described`; without one
/// when the description omits it (Menura DSC-3.7).
fn field_element(parts: &[String], described: &ModelDescriptionDocument) -> Element {
    let reference = parts.join(".");
    described
        .datasets
        .iter()
        .filter(|dataset| parts.first() == Some(&dataset.name))
        .flat_map(|dataset| &dataset.fields)
        .find(|field| field.reference == reference)
        .map_or_else(
            || Element::without_meaning(ElementKind::Field, &reference),
            |field| {
                Element::new(
                    ElementKind::Field,
                    &field.reference,
                    field.label.as_ref(),
                    field.description.as_ref(),
                )
            },
        )
}

/// The metric whose reference has the parts `parts`, as [`field_element`].
fn metric_element(parts: &[String], described: &ModelDescriptionDocument) -> Element {
    let reference = parts.join(".");
    described
        .metrics
        .iter()
        .find(|metric| metric.reference == reference)
        .map_or_else(
            || Element::without_meaning(ElementKind::Metric, &reference),
            |metric| {
                Element::new(
                    ElementKind::Metric,
                    &metric.reference,
                    metric.label.as_ref(),
                    metric.description.as_ref(),
                )
            },
        )
}
