//! The documents of the generated model: the same [`Shape`] always gives the same bytes.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::shape::Shape;

/// The version of Ossie of the model.
const OSSIE: &str = "0.1.1";
/// Who may read the model: the role of the measured requests.
const SECURITY: &str = r#"{"namespace": "menura", "version": 1, "security_context": {"roles": ["analyst"], "attributes": []}}"#;
/// Who may read each dataset.
const ACCESS: &str =
    r#"{"namespace": "menura", "version": 1, "access": {"mode": "roles", "roles": ["analyst"]}}"#;
/// The aggregates of the metrics, in turn.
const AGGREGATES: [&str; 5] = ["SUM", "COUNT", "AVG", "MIN", "MAX"];

/// One dataset: its name and its columns, the key first.
struct Dataset {
    name: String,
    columns: Vec<Column>,
}

/// One column, which is a field of the same name.
struct Column {
    name: String,
    text: bool,
}

impl Column {
    const fn integer(name: String) -> Self {
        Self { name, text: false }
    }
}

/// The model document of `shape`, in YAML.
#[must_use]
pub fn model(shape: &Shape) -> Vec<u8> {
    let mut text = format!(
        "version: \"{OSSIE}\"\nsemantic_model:\n  - name: benchmark\n{}    datasets:\n",
        extension("    ", SECURITY)
    );
    for dataset in datasets(shape) {
        dataset_text(&mut text, &dataset);
    }
    text.push_str("    relationships:\n");
    for fact in 0..shape.facts {
        for join in 0..shape.joins {
            relationship_text(&mut text, fact, shape.joined(fact, join));
        }
    }
    text.push_str("    metrics:\n");
    for fact in 0..shape.facts {
        for metric in 0..shape.metrics {
            metric_text(&mut text, shape, fact, metric);
        }
    }
    text.into_bytes()
}

/// The catalog schema document of `shape`: one relation per dataset, in the order of their
/// sources.
#[must_use]
pub fn catalog_schema(shape: &Shape) -> Vec<u8> {
    let mut datasets = datasets(shape);
    datasets.sort_by(|left, right| left.name.cmp(&right.name));
    let relations: Vec<Value> = datasets.iter().map(relation).collect();
    json!({
        "contract": "menura.catalog_schema",
        "contract_version": "1.1.0",
        "document_id": {"origin": "accipiter-benchmarks", "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": relations,
    })
    .to_string()
    .into_bytes()
}

/// The question measured: two metrics of the first fact by an attribute of a dimension it joins.
#[must_use]
pub fn question(shape: &Shape) -> Value {
    let dimension = dimension_name(shape.joined(0, 0));
    json!({
        "dimensions": [format!("{dimension}.{dimension}_attribute_01")],
        "metrics": [
            {"metric": metric_name(0, 0), "alias": "first"},
            {"metric": metric_name(0, 1), "alias": "second"},
        ],
    })
}

fn fact_name(fact: usize) -> String {
    format!("fact_{:03}", fact + 1)
}

fn dimension_name(dimension: usize) -> String {
    format!("dimension_{:03}", dimension + 1)
}

fn metric_name(fact: usize, metric: usize) -> String {
    format!("{}_metric_{:03}", fact_name(fact), metric + 1)
}

/// The measures of a fact: the fields that are neither its key nor those of its dimensions.
const fn measures(shape: &Shape) -> usize {
    shape.fields - 1 - shape.joins
}

fn datasets(shape: &Shape) -> Vec<Dataset> {
    let facts = (0..shape.facts).map(|fact| {
        let name = fact_name(fact);
        let keys = (0..shape.joins).map(|join| dimension_name(shape.joined(fact, join)));
        let measures = (1..=measures(shape)).map(|measure| format!("measure_{measure:02}"));
        let columns = std::iter::once(name.clone())
            .chain(keys)
            .map(|key| format!("{key}_id"))
            .chain(measures)
            .map(Column::integer)
            .collect();
        Dataset { name, columns }
    });
    let dimensions = (0..shape.dimensions).map(|dimension| {
        let name = dimension_name(dimension);
        let mut columns = vec![Column::integer(format!("{name}_id"))];
        columns.extend((1..shape.fields).map(|attribute| Column {
            name: format!("{name}_attribute_{attribute:02}"),
            text: true,
        }));
        Dataset { name, columns }
    });
    facts.chain(dimensions).collect()
}

fn extension(indent: &str, data: &str) -> String {
    format!(
        "{indent}custom_extensions:\n{indent}  - vendor_name: COMMON\n{indent}    data: '{data}'\n"
    )
}

fn expression(text: &str) -> String {
    format!("{{dialects: [{{dialect: ANSI_SQL, expression: '{text}'}}]}}")
}

/// Adds `line` and a line break to `text`.
fn line(text: &mut String, line: std::fmt::Arguments<'_>) {
    // Writing to a string never fails.
    let _ = writeln!(text, "{line}");
}

fn dataset_text(text: &mut String, dataset: &Dataset) {
    let name = &dataset.name;
    line(text, format_args!("      - name: {name}"));
    line(text, format_args!("        source: bench.main.{name}"));
    line(text, format_args!("        primary_key: [{name}_id]"));
    line(text, format_args!("        fields:"));
    for column in &dataset.columns {
        line(text, format_args!("          - name: {}", column.name));
        let expression = expression(&column.name);
        line(text, format_args!("            expression: {expression}"));
    }
    text.push_str(&extension("        ", ACCESS));
}

fn relationship_text(text: &mut String, fact: usize, dimension: usize) {
    let (from, to) = (fact_name(fact), dimension_name(dimension));
    line(text, format_args!("      - name: {from}_{to}"));
    line(text, format_args!("        from: {from}"));
    line(text, format_args!("        to: {to}"));
    line(text, format_args!("        from_columns: [{to}_id]"));
    line(text, format_args!("        to_columns: [{to}_id]"));
}

fn metric_text(text: &mut String, shape: &Shape, fact: usize, metric: usize) {
    let aggregate = AGGREGATES.get(metric % AGGREGATES.len());
    let measure = metric / AGGREGATES.len() % measures(shape) + 1;
    let measured = format!(
        "{}({}.measure_{measure:02})",
        aggregate.unwrap_or(&"SUM"),
        fact_name(fact)
    );
    line(
        text,
        format_args!("      - name: {}", metric_name(fact, metric)),
    );
    line(
        text,
        format_args!("        expression: {}", expression(&measured)),
    );
}

fn relation(dataset: &Dataset) -> Value {
    let columns: Vec<Value> = dataset
        .columns
        .iter()
        .map(|column| {
            let (logical_type, physical_type) = if column.text {
                (json!({"kind": "text"}), "VARCHAR")
            } else {
                let integer = json!({"kind": "integer", "bits": 32, "signed": true});
                (integer, "INTEGER")
            };
            json!({"name": column.name, "logical_type": logical_type,
                "physical_type": physical_type, "nullable": false})
        })
        .collect();
    json!({"source": format!("bench.main.{}", dataset.name), "columns": columns})
}
