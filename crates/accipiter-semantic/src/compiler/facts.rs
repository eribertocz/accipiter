//! What the request path reads of a Menura plan (`PlanFacts`), and the meaning of each column
//! from the description of the model the user can see (RCP-2.6).

use std::collections::BTreeSet;
use std::time::Duration;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ColumnMeaning, CompileFailure, PlanFacts, PlanLimits, PublishedTable, ResultColumn,
};
use menura_core::{CompiledPlanDocument, DescribeResult, Handle, describe};
use serde::Serialize;
use serde_json::Value;

use super::elements::{Element, ElementKind, elements};
use crate::inputs::LoadedModel;

/// The facts of `plan`, compiled from `question` on `handle`, which is `model` with its catalog
/// state, for the security context `context`.
pub(super) fn plan_facts(
    plan: &CompiledPlanDocument,
    question: &RequestForm,
    model: &LoadedModel,
    handle: &Handle,
    context: &[u8],
) -> Result<PlanFacts, CompileFailure> {
    let DescribeResult::Description(described) = describe(handle, context) else {
        return Err(CompileFailure::Internal);
    };
    let elements = elements(plan, question, model, &described)?;
    let mut metrics = Vec::new();
    let mut dimensions = Vec::new();
    let mut result_schema = Vec::new();
    let mut columns = Vec::new();
    for (column, element) in plan.result_schema.iter().zip(elements) {
        match (&element, question) {
            (Some(element), _) => match element.kind {
                ElementKind::Metric => metrics.push(element.reference.clone()),
                ElementKind::Field => dimensions.push(element.reference.clone()),
            },
            // The wide-table form writes what the request names, and it names neither a rank nor
            // the column of `grouping_sets`, whose role is that of a metric (AUD-3.1b).
            (None, RequestForm::Query(_)) => {}
            (None, RequestForm::Sql(_)) => match text(&column.role)?.as_str() {
                "metric" => metrics.push(column.name.clone()),
                "dimension" => dimensions.push(column.name.clone()),
                _ => {}
            },
        }
        columns.push(meaning(&column.name, element));
        result_schema.push(ResultColumn {
            name: column.name.clone(),
            logical_type: serde_json::to_value(&column.logical_type)
                .map_err(|_| CompileFailure::Internal)?,
            nullable: column.nullable,
        });
    }
    Ok(PlanFacts {
        dialect: text(&plan.dialect)?,
        data_source: plan.data_source.clone(),
        result_schema,
        limits: PlanLimits {
            timeout: Some(Duration::from_millis(plan.limits.timeout_ms)),
            max_rows: plan.limits.max_rows,
        },
        plan_hash: plan.cache_key.plan_hash.as_str().to_owned(),
        cache_key: plan.cache_key.key.as_str().to_owned(),
        producer: producer(&plan.producer.compiler_version),
        warnings: plan
            .warnings
            .iter()
            .map(|warning| warning.code.clone())
            .collect(),
        tables_read: tables_read(plan),
        columns,
        metrics,
        dimensions,
    })
}

/// The producer as the request path records it: `menura <compiler_version>` (AUD-3.1).
pub(super) fn producer(compiler_version: &impl std::fmt::Display) -> String {
    format!("menura {compiler_version}")
}

/// The relations the plan needs, as the catalog names them: those the executor reads (EXD-4.1,
/// RCP-2.3).
fn tables_read(plan: &CompiledPlanDocument) -> BTreeSet<String> {
    let inputs = plan
        .lineage
        .iter()
        .flat_map(|entry| &entry.physical_inputs)
        .map(|input| input.source.as_str());
    let versions = plan
        .cache_key
        .data_versions
        .as_ref()
        .map(|versions| versions.iter().map(|version| version.source.as_str()));
    PublishedTable::needed_sources(inputs, versions)
}

/// The meaning of the column `name`: that of the element it shows, empty without one (RCP-2.6a).
fn meaning(name: &str, element: Option<Element>) -> ColumnMeaning {
    let (label, description) =
        element.map_or_default(|element| (element.label, element.description));
    ColumnMeaning {
        name: name.to_owned(),
        label,
        description,
    }
}

/// The text of a value that serializes as a JSON string, such as a dialect or a role.
fn text<T: Serialize>(value: &T) -> Result<String, CompileFailure> {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => Ok(text),
        _ => Err(CompileFailure::Internal),
    }
}
