//! The table of personal-data marks, from Menura's `dependencies` and the `pii` of a Mergus
//! manifest (AUD-4.5 to AUD-4.10). The manifest is the example `with_pii.json` Mergus publishes
//! (TST-3.5); the models over it are invented.

#![cfg(test)]

mod common;

use std::path::PathBuf;

use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, FieldPrivacy, ManifestId, ModelPrivacy,
    ModelRegistryError, ModelVersion, ModelVersions, PersonalColumns, PersonalMarks, PortFuture,
    StoreError, UtcTimestamp,
};
use accipiter_semantic::{LoadedModels, MarkTable, PersonalDataMarks, SemanticDescriber};
use serde_json::{Value, json};

/// The Mergus commit of TEC-3.
const MERGUS_COMMIT: &str = "18500eee8b6f0ca7aefe2bed6f863f5e76606696";

/// A model over the tables of `with_pii.json`, by their `name` (AUD-4.5), and a dataset over a relation no manifest table
/// has.
const MODEL: &str = r#"version: "0.1.1"
semantic_model:
  - name: shop
    datasets:
      - name: orders
        source: orders
        primary_key: [order_id]
        fields:
          - name: order_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'order_id'}]}
          - name: amount
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'amount'}]}
          - name: email
            expression: {dialects: [{dialect: ANSI_SQL, expression: '"Email"'}]}
          - name: email_length
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'LENGTH("Email")'}]}
          - name: tax_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'tax_id'}]}
      - name: events
        source: events
        primary_key: [event_id]
        fields:
          - name: event_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'event_id'}]}
          - name: user_email
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'user_email'}]}
      - name: visits
        source: visits
        primary_key: [visit_id]
        fields:
          - name: visit_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'visit_id'}]}
    metrics:
      - name: revenue
        expression: {dialects: [{dialect: ANSI_SQL, expression: 'SUM(orders.amount)'}]}
      - name: buyers
        expression: {dialects: [{dialect: ANSI_SQL, expression: 'COUNT(DISTINCT orders.email)'}]}
      - name: event_count
        expression: {dialects: [{dialect: ANSI_SQL, expression: 'COUNT(events.event_id)'}]}
"#;

/// A model whose access rule reads a personal column.
const RULED_MODEL: &str = r#"version: "0.1.1"
semantic_model:
  - name: bank
    custom_extensions:
      - vendor_name: COMMON
        data: '{"namespace": "menura", "version": 1, "security_context": {"roles": ["teller"], "attributes": [{"name": "email", "type": "text"}]}}'
    datasets:
      - name: accounts
        source: orders
        primary_key: [order_id]
        fields:
          - name: order_id
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'order_id'}]}
          - name: amount
            expression: {dialects: [{dialect: ANSI_SQL, expression: 'amount'}]}
          - name: contact
            expression: {dialects: [{dialect: ANSI_SQL, expression: '"Email"'}]}
        custom_extensions:
          - vendor_name: COMMON
            data: '{"namespace": "menura", "version": 1, "row_access": [{"name": "own", "condition": "contact = USER_ATTRIBUTE(''email'')", "roles": ["teller"]}]}'
"#;

fn integer(name: &str) -> Value {
    json!({"name": name, "logical_type": {"kind": "integer", "bits": 32, "signed": true},
           "physical_type": "INTEGER", "nullable": false})
}

fn text(name: &str) -> Value {
    json!({"name": name, "logical_type": {"kind": "text"}, "physical_type": "VARCHAR",
           "nullable": false})
}

/// The catalog schema of the relations of [`MODEL`].
fn catalog() -> CatalogDocuments {
    let schema = json!({
        "contract": "menura.catalog_schema",
        "contract_version": "1.1.0",
        "document_id": {"origin": "test:shop", "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": [
            {"source": "orders", "columns": [integer("order_id"), integer("amount"),
                text("Email"), text("tax_id")]},
            {"source": "events", "columns": [integer("event_id"), text("user_email")]},
            {"source": "visits", "columns": [integer("visit_id")]}
        ]
    });
    CatalogDocuments::new(serde_json::to_vec(&schema).unwrap(), b"{}".to_vec())
}

/// The example manifest `with_pii.json` of Mergus, or `None` when the upstream data is absent
/// outside CI.
fn with_pii() -> Option<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/mergus")
        .join(MERGUS_COMMIT)
        .join("schemas/mergus_manifest/v1/valid/with_pii.json");
    let Ok(bytes) = std::fs::read(&path) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "the Mergus examples are absent: run `just upstream`"
        );
        println!("skip: the Mergus examples are absent; run `just upstream`");
        return None;
    };
    Some(serde_json::from_slice(&bytes).unwrap())
}

/// The personal columns of `manifest`, every column of each table's `pii`.
fn personal_columns(manifest: &Value) -> PersonalColumns {
    let mut columns = PersonalColumns::new();
    for table in manifest["tables"].as_array().unwrap() {
        let listed = table["pii"].as_array().into_iter().flatten();
        columns.add_table(
            table["name"].as_str().unwrap(),
            listed.map(|entry| entry["column"].as_str().unwrap().to_owned()),
        );
    }
    columns
}

fn marks() -> Option<PersonalDataMarks> {
    let columns = personal_columns(&with_pii()?);
    Some(PersonalDataMarks::build(
        MODEL.as_bytes(),
        &catalog(),
        Some(&columns),
    ))
}

#[test]
fn aud_4_5_with_pii_marks_exactly_the_fields_and_metrics_that_read_its_labelled_columns() {
    let Some(marks) = marks() else { return };
    let fields = [
        ("ORDERS.ORDER_ID", false),
        ("ORDERS.AMOUNT", false),
        ("ORDERS.EMAIL", true),
        ("ORDERS.EMAIL_LENGTH", true),
        ("ORDERS.TAX_ID", true),
        ("EVENTS.EVENT_ID", false),
        ("EVENTS.USER_EMAIL", false),
    ];
    for (field, personal) in fields {
        assert_eq!(marks.is_personal_field(field), personal, "{field}");
    }
    let metrics = [("REVENUE", false), ("BUYERS", true), ("EVENT_COUNT", false)];
    for (metric, personal) in metrics {
        assert_eq!(marks.is_personal_metric(metric), personal, "{metric}");
    }
}

#[test]
fn aud_4_5_a_column_labelled_only_pseudonymized_is_personal() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("ORDERS.TAX_ID"));
}

#[test]
fn aud_4_5_a_metric_counting_a_personal_column_is_personal() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_metric("BUYERS"));
}

#[test]
fn aud_4_6_a_column_quoted_and_in_another_case_in_the_model_is_marked() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("ORDERS.EMAIL"));
    let mut upper = PersonalColumns::new();
    upper.add_table("orders", ["\"EMAIL\"".to_owned()]);
    upper.add_table("events", []);
    upper.add_table("visits", []);
    let marks = PersonalDataMarks::build(MODEL.as_bytes(), &catalog(), Some(&upper));
    assert!(marks.is_personal_field("ORDERS.EMAIL"));
    assert!(!marks.is_personal_field("ORDERS.TAX_ID"));
}

#[test]
fn aud_4_7_a_field_computed_from_a_personal_column_is_marked() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("ORDERS.EMAIL_LENGTH"));
}

#[test]
fn aud_4_8_a_field_of_a_dataset_whose_access_rule_reads_a_personal_column_is_marked() {
    let Some(manifest) = with_pii() else { return };
    let marks = PersonalDataMarks::build(
        RULED_MODEL.as_bytes(),
        &catalog(),
        Some(&personal_columns(&manifest)),
    );
    assert!(marks.is_personal_field("ACCOUNTS.AMOUNT"));
    assert!(marks.is_personal_field("ACCOUNTS.ORDER_ID"));
    let without = PersonalDataMarks::build(RULED_MODEL.as_bytes(), &catalog(), Some(&columns(&[])));
    assert!(
        !without.is_personal_field("ACCOUNTS.AMOUNT"),
        "the model loads"
    );
}

#[test]
fn aud_4_9_a_source_that_no_manifest_table_has_is_personal() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("VISITS.VISIT_ID"));
}

#[test]
fn aud_4_9_a_manifest_table_without_pii_has_no_personal_column() {
    let Some(marks) = marks() else { return };
    assert!(!marks.is_personal_field("EVENTS.USER_EMAIL"));
}

#[test]
fn aud_4_9_what_cannot_be_determined_is_personal() {
    let unread = PersonalDataMarks::build(MODEL.as_bytes(), &catalog(), None);
    assert!(unread.is_personal_field("ORDERS.ORDER_ID"));
    assert!(unread.is_personal_metric("REVENUE"));
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("ORDERS.UNKNOWN"));
    assert!(marks.is_personal_metric("UNKNOWN"));
    let not_loaded = PersonalDataMarks::build(b"not a model", &catalog(), None);
    assert!(not_loaded.is_personal_field("ORDERS.ORDER_ID"));
}

fn publication(manifest_id: &str, columns: PersonalColumns) -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new(manifest_id).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog(),
    )
    .with_personal_columns(columns)
}

fn columns(personal: &[&str]) -> PersonalColumns {
    let mut columns = PersonalColumns::new();
    columns.add_table("orders", personal.iter().map(|column| (*column).to_owned()));
    columns.add_table("events", []);
    columns.add_table("visits", []);
    columns
}

fn model(version: &str, content: &str) -> ActiveModel {
    ActiveModel::new(
        ModelVersion::new(version).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        content.as_bytes().to_vec(),
    )
}

#[test]
fn aud_4_10_the_marks_follow_a_new_publication_when_the_model_does_not_change() {
    let table = MarkTable::new();
    let active = model(&"4f2a".repeat(16), MODEL);
    let first = publication("4bf92f3577b34da6a3ce929d0e0e4736", columns(&["email"]));
    assert!(
        !table
            .marks(&active, &first)
            .is_personal_field("ORDERS.AMOUNT")
    );
    let tagged = publication("00f067aa0ba902b7a3ce929d0e0e4736", columns(&["amount"]));
    let marks = table.marks(&active, &tagged);
    assert!(marks.is_personal_field("ORDERS.AMOUNT"));
    assert!(!marks.is_personal_field("ORDERS.EMAIL"));
}

#[test]
fn aud_4_10_the_marks_follow_a_new_model() {
    let table = MarkTable::new();
    let adopted = publication("4bf92f3577b34da6a3ce929d0e0e4736", columns(&["email"]));
    let first = model(&"4f2a".repeat(16), MODEL);
    assert!(
        table
            .marks(&first, &adopted)
            .is_personal_field("ORDERS.EMAIL")
    );
    let renamed = MODEL.replace("name: email\n", "name: contact\n");
    let second = model(&"5b3c".repeat(16), &renamed);
    let marks = table.marks(&second, &adopted);
    assert!(marks.is_personal_field("ORDERS.CONTACT"));
    assert!(
        marks.is_personal_field("ORDERS.EMAIL"),
        "no longer in the model, so undetermined"
    );
    let same = table.marks(&second, &adopted);
    assert!(std::sync::Arc::ptr_eq(&marks, &same), "not recomputed");
}

#[test]
fn aud_4_1_a_value_is_masked_when_its_field_is_marked_or_undetermined() {
    let Some(marks) = marks() else { return };
    assert!(marks.is_personal_field("ORDERS.EMAIL"), "marked");
    assert!(marks.is_personal_field("VISITS.VISIT_ID"), "undetermined");
    assert!(
        !marks.is_personal_field("ORDERS.AMOUNT"),
        "written in clear"
    );
}

#[test]
fn aud_4_10_a_session_pinned_to_another_publication_does_not_compute_the_marks_again() {
    let table = MarkTable::new();
    let active = model(&"4f2a".repeat(16), MODEL);
    let publications = [
        "4bf92f3577b34da6a3ce929d0e0e4736",
        "00f067aa0ba902b7a3ce929d0e0e4736",
    ]
    .map(|manifest_id| publication(manifest_id, columns(&["email"])));
    let marks = |index: usize| table.marks(&active, &publications[index]);
    let first = [marks(0), marks(1)];
    for (index, computed) in first.iter().enumerate() {
        assert!(std::sync::Arc::ptr_eq(computed, &marks(index)));
    }
}

#[test]
fn dis_9_2_only_a_field_known_not_to_be_personal_may_be_searched_by_value() {
    let table = MarkTable::new();
    let active = model(&"4f2a".repeat(16), MODEL);
    let adopted = publication("4bf92f3577b34da6a3ce929d0e0e4736", columns(&["tax_id"]));
    let fields = [
        "ORDERS.EMAIL",
        "ORDERS.TAX_ID",
        "ORDERS.UNKNOWN",
        "orders.email",
    ];
    let known = &fields.map(str::to_owned);
    let known = common::block_on(table.known_not_personal(&active, &adopted, known));
    assert_eq!(known, [true, false, false, false]);
    let ruled = model(&"5b3c".repeat(16), RULED_MODEL);
    let adopted = publication("4bf92f3577b34da6a3ce929d0e0e4736", columns(&["email"]));
    let known = &["ACCOUNTS.AMOUNT".to_owned()];
    let known = common::block_on(table.known_not_personal(&ruled, &adopted, known));
    assert_eq!(
        known,
        [false],
        "its row rule reads a personal column (AUD-4.8)"
    );
}

/// [`MODEL`] with a metric that reads a personal column in its filter, one that reads it through
/// another metric, and one that reads another metric with none.
fn model_of_metrics() -> String {
    let metrics = [
        (
            "reachable",
            "SUM(orders.amount) FILTER (WHERE orders.email IS NOT NULL)",
        ),
        ("per_buyer", "AGG(revenue) / AGG(buyers)"),
        ("per_event", "AGG(revenue) / AGG(event_count)"),
    ];
    let mut model = MODEL.to_owned();
    for (name, expression) in metrics {
        let metric = format!(
            "      - name: {name}\n        expression: {{dialects: [{{dialect: ANSI_SQL, expression: '{expression}'}}]}}\n"
        );
        model.push_str(&metric);
    }
    model
}

/// The registry that holds one model, or fails.
struct Registry(Result<Vec<u8>, ModelRegistryError>);

impl ModelVersions for Registry {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(async { self.0.clone() })
    }
}

/// The marks the catalog shows of the model `content`, over the personal columns `columns`.
fn marks_of_the_catalog(
    content: Result<Vec<u8>, ModelRegistryError>,
    columns: Option<PersonalColumns>,
) -> Result<std::sync::Arc<dyn PersonalMarks>, ModelRegistryError> {
    let loaded = std::sync::Arc::new(LoadedModels::new());
    let describer = SemanticDescriber::new(std::sync::Arc::new(Registry(content)), loaded);
    let documents = match columns {
        Some(columns) => catalog().with_personal_columns(columns),
        None => catalog(),
    };
    let version = ModelVersion::new(&"4f2a".repeat(16)).unwrap();
    common::block_on(describer.marks(&version, &documents))
}

#[test]
fn dis_1_5a_a_metric_is_marked_by_what_it_reads_also_in_a_filter_or_another_metric() {
    let content = model_of_metrics().into_bytes();
    let marks = marks_of_the_catalog(Ok(content), Some(columns(&["email"]))).unwrap();
    for (metric, personal) in [
        ("REVENUE", false),
        ("BUYERS", true),
        ("REACHABLE", true),
        ("PER_BUYER", true),
        ("PER_EVENT", false),
        ("UNKNOWN", true),
    ] {
        assert_eq!(marks.is_personal_metric(metric), personal, "{metric}");
    }
    for (field, personal) in [
        ("ORDERS.EMAIL", true),
        ("ORDERS.AMOUNT", false),
        ("ORDERS.UNKNOWN", true),
    ] {
        assert_eq!(marks.is_personal_field(field), personal, "{field}");
    }
}

#[test]
fn dis_1_5a_what_cannot_be_determined_is_marked() {
    let content = model_of_metrics().into_bytes();
    let unread = marks_of_the_catalog(Ok(content.clone()), None).unwrap();
    assert!(unread.is_personal_metric("REVENUE"));
    // No table of the manifest has the source of `orders`.
    let mut others = PersonalColumns::new();
    others.add_table("events", []);
    let marks = marks_of_the_catalog(Ok(content), Some(others)).unwrap();
    assert!(marks.is_personal_metric("REVENUE"));
    assert!(marks.is_personal_field("ORDERS.AMOUNT"));
    assert!(!marks.is_personal_metric("EVENT_COUNT"));
    let failure = marks_of_the_catalog(
        Err(ModelRegistryError::Storage(StoreError::Unavailable)),
        None,
    );
    assert_eq!(
        failure.err(),
        Some(ModelRegistryError::Storage(StoreError::Unavailable))
    );
}
