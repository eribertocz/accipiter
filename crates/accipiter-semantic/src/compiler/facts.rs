//! What the request path reads of a Menura plan (`PlanFacts`), and the meaning of each column
//! from the description of the model the user can see (RCP-2.6).

use std::collections::BTreeSet;
use std::time::Duration;

use accipiter_ports::{
    ColumnMeaning, CompileFailure, PlanFacts, PlanLimits, PublishedTable, ResultColumn,
};
use menura_core::{
    CompiledPlanDocument, DescribeResult, Handle, ModelDescriptionDocument, describe,
};
use serde::Serialize;
use serde_json::Value;

/// The facts of `plan`, compiled on `handle` for the security context `context`.
pub(super) fn plan_facts(
    plan: &CompiledPlanDocument,
    handle: &Handle,
    context: &[u8],
) -> Result<PlanFacts, CompileFailure> {
    let description = match describe(handle, context) {
        DescribeResult::Description(description) => Some(description),
        DescribeResult::Error(_) => None,
    };
    let mut metrics = Vec::new();
    let mut dimensions = Vec::new();
    let mut result_schema = Vec::new();
    let mut columns = Vec::new();
    for column in &plan.result_schema {
        let reference = model_reference(plan, &column.name);
        match text(&column.role)?.as_str() {
            "metric" => metrics.push(reference.clone()),
            _ => dimensions.push(reference.clone()),
        }
        columns.push(meaning(description.as_deref(), &column.name, &reference));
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

/// The element of the model a column computes: the one model input of its lineage, or the
/// column name when it has none or several.
fn model_reference(plan: &CompiledPlanDocument, column: &str) -> String {
    plan.lineage
        .iter()
        .find(|entry| entry.output == column)
        .and_then(|entry| match entry.model_inputs.as_slice() {
            [input] => Some(input.clone()),
            _ => None,
        })
        .unwrap_or_else(|| column.to_owned())
}

/// The label and description of `reference` in the description the user can see (RCP-2.6);
/// empty when the description does not name it.
fn meaning(
    description: Option<&ModelDescriptionDocument>,
    name: &str,
    reference: &str,
) -> ColumnMeaning {
    let found = description.and_then(|description| {
        let fields = description
            .datasets
            .iter()
            .flat_map(|dataset| &dataset.fields)
            .find(|field| field.reference == reference)
            .map(|field| (field.label.clone(), field.description.clone()));
        fields.or_else(|| {
            description
                .metrics
                .iter()
                .find(|metric| metric.reference == reference)
                .map(|metric| (metric.label.clone(), metric.description.clone()))
        })
    });
    let (label, text) = found.unwrap_or_default();
    ColumnMeaning {
        name: name.to_owned(),
        label: label.unwrap_or_default(),
        description: text.unwrap_or_default(),
    }
}

/// The text of a value that serializes as a JSON string, such as a dialect or a role.
fn text<T: Serialize>(value: &T) -> Result<String, CompileFailure> {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => Ok(text),
        _ => Err(CompileFailure::Internal),
    }
}
