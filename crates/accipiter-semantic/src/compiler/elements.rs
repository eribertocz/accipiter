//! The element of the model that each column of a plan shows (RCP-2.6a, AUD-3.1b): in the
//! wide-table form, the one the request names; in the SQL form, the one that accounts for
//! everything the column reads, from the `lineage` of the plan and the `dependencies` of the
//! model. The alias of a column never decides it.

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::CompileFailure;
use menura_core::{
    CompiledPlanDocument, Handle, ModelDependenciesDocument, ModelDescriptionDocument, dependencies,
};
use serde_json::{Map, Value};

use super::names::normalized_parts;

/// The prefix of a field in `model_inputs` and in the `object` of `dependencies` (PLN-4.4).
const FIELD: &str = "field:";
/// The prefix of a metric in `model_inputs` and in the `object` of `dependencies` (PLN-4.4).
const METRIC: &str = "metric:";

/// The element a column shows: its reference as `describe` writes it, and its meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Element {
    /// The reference.
    pub(super) reference: String,
    /// The declared label; empty when there is none or it is not known to be the column's.
    pub(super) label: String,
    /// The declared description; empty as the label.
    pub(super) description: String,
}

impl Element {
    fn new(reference: &str, label: Option<&String>, description: Option<&String>) -> Self {
        Self {
            reference: reference.to_owned(),
            label: label.cloned().unwrap_or_default(),
            description: description.cloned().unwrap_or_default(),
        }
    }

    fn without_meaning(reference: &str) -> Self {
        Self::new(reference, None, None)
    }
}

/// The element of each column of `plan`, in the order of the result; `None` for a column with
/// no element, a rank included. `described` is what the user can see of the model.
pub(super) fn elements(
    plan: &CompiledPlanDocument,
    question: &RequestForm,
    handle: &Handle,
    described: &ModelDescriptionDocument,
) -> Result<Vec<Option<Element>>, CompileFailure> {
    match question {
        RequestForm::Query(query) => {
            let mut named = named_elements(query, described);
            named.resize(plan.result_schema.len(), None);
            Ok(named)
        }
        RequestForm::Sql(_) => {
            let model = dependencies(handle).map_err(|_| CompileFailure::Internal)?;
            Ok(plan
                .lineage
                .iter()
                .map(|entry| {
                    let object = covering_object(&entry.model_inputs, &model)?;
                    // A column of the SQL form may be an expression over the element, so the
                    // meaning of the element is not said of it (RCP-2.6a).
                    described_reference(object, described).map(Element::without_meaning)
                })
                .collect())
        }
    }
}

/// The elements that `query` names: its dimensions, then its metrics, which are the first
/// columns of the result, in that order (Menura E1-5); the ranks follow them.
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
/// the metric that itself reads all the others; one that reads none is the only field it reads,
/// since a field never reads another field (Menura E0D-3). The relationships of a join
/// (SQJ-6.2) are not read by the column, so they never decide.
fn covering_object<'a>(inputs: &'a [String], model: &ModelDependenciesDocument) -> Option<&'a str> {
    let of_kind = |prefix: &'static str| {
        inputs
            .iter()
            .map(String::as_str)
            .filter(move |input| input.starts_with(prefix))
    };
    if of_kind(METRIC).next().is_none() {
        let mut fields = of_kind(FIELD);
        return fields.next().filter(|_| fields.next().is_none());
    }
    of_kind(METRIC).find(|candidate| {
        let entry = model
            .metrics
            .iter()
            .find(|metric| metric.object == *candidate);
        entry.is_some_and(|entry| {
            of_kind(METRIC).all(|other| {
                other == *candidate || entry.model_inputs.iter().any(|input| input == other)
            })
        })
    })
}

/// The reference in `described` of `object`, a `field:` or a `metric:` of the plan; `None` when
/// the user cannot see such an element.
fn described_reference<'a>(
    object: &str,
    described: &'a ModelDescriptionDocument,
) -> Option<&'a str> {
    let (mut fields, mut metrics) = (
        described.datasets.iter().flat_map(|listed| &listed.fields),
        described.metrics.iter(),
    );
    if let Some(name) = object.strip_prefix(METRIC) {
        let metric = metrics.find(|metric| metric.reference == name)?;
        return Some(&metric.reference);
    }
    let name = object.strip_prefix(FIELD)?;
    let field = fields.find(|field| field.reference == name)?;
    Some(&field.reference)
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
            || Element::without_meaning(&reference),
            |field| {
                Element::new(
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
            || Element::without_meaning(&reference),
            |metric| {
                Element::new(
                    &metric.reference,
                    metric.label.as_ref(),
                    metric.description.as_ref(),
                )
            },
        )
}
