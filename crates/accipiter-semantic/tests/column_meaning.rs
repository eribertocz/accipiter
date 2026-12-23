//! Which element of the model each column shows, through the real compiler: the names of
//! `asked` (AUD-3.1b) and the label and description of the receipt (RCP-2.6, RCP-2.6a). The
//! model and its catalog are invented.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, CompileRequest, CompiledPlan, Compiler,
    Identity, IssuerId, Lane, ManifestId, ModelVersion, Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::{Value, json};

/// Orders with a row policy over their region and a margin that only an administrator sees, and
/// the history of the customers, reached at the time of the order.
const MODEL: &str = include_str!("column_meaning/model.yaml");

fn relation(source: &str, columns: &[(&str, &str)]) -> Value {
    let columns: Vec<Value> = columns
        .iter()
        .map(|(name, kind)| {
            let (logical_type, physical_type) = match *kind {
                "integer" => (
                    json!({"kind": "integer", "bits": 32, "signed": true}),
                    "INTEGER",
                ),
                "date" => (json!({"kind": "date"}), "DATE"),
                _ => (json!({"kind": "text"}), "VARCHAR"),
            };
            json!({"name": name, "logical_type": logical_type, "physical_type": physical_type,
                   "nullable": false})
        })
        .collect();
    json!({"source": source, "columns": columns})
}

fn catalog() -> CatalogDocuments {
    let schema = json!({
        "contract": "menura.catalog_schema",
        "contract_version": "1.1.0",
        "document_id": {"origin": "test:shop", "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": [
            relation("shop.customers", &[("customer_id", "integer"), ("segment", "text"),
                ("valid_from", "date"), ("valid_to", "date")]),
            relation("shop.orders", &[("order_id", "integer"), ("customer_id", "integer"),
                ("ordered_on", "date"), ("status", "text"), ("region", "text"),
                ("store_id", "integer"), ("amount", "integer"), ("cost", "integer")]),
            relation("shop.stores", &[("store_id", "integer"), ("city", "text")]),
        ]
    });
    let version = |source: &str| {
        json!({"source": source, "row_count_estimate": 3,
               "version": {"origin": "test:shop", "snapshot": "1"}})
    };
    let state = json!({
        "contract": "menura.catalog_state",
        "contract_version": "1.1.0",
        "document_id": {"origin": "test:shop", "snapshot": "state-1"},
        "schema_document_id": {"origin": "test:shop", "snapshot": "1"},
        "relations": [version("shop.customers"), version("shop.orders"),
            version("shop.stores")]
    });
    CatalogDocuments::new(
        serde_json::to_vec(&schema).unwrap(),
        serde_json::to_vec(&state).unwrap(),
    )
}

fn identity(role: &str) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from([role.to_owned()]),
        attributes: BTreeMap::from([("region".to_owned(), json!("North"))]),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

fn compile(question: &RequestForm) -> CompiledPlan {
    let model = ActiveModel::new(
        ModelVersion::new(&"d".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        MODEL.as_bytes().to_vec(),
    );
    let publication = AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog(),
    );
    let identity = identity("analyst");
    let request = CompileRequest {
        model: &model,
        publication: &publication,
        question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity: &identity,
    };
    SemanticCompiler::new().compile(&request).unwrap()
}

/// The plan of a wide-table request, with the members `extension` of Menura's extension.
fn wide(dimensions: &Value, metrics: &Value, extension: &Value) -> CompiledPlan {
    let mut data = json!({"namespace": "menura", "version": 1});
    for (key, value) in extension.as_object().unwrap() {
        data[key] = value.clone();
    }
    let question = json!({"dimensions": dimensions, "metrics": metrics,
        "nonportable_extensions": [{"vendor_name": "COMMON", "data": data}]});
    compile(&RequestForm::Query(question.as_object().unwrap().clone()))
}

fn sql(text: &str) -> CompiledPlan {
    compile(&RequestForm::Sql(text.to_owned().try_into().unwrap()))
}

/// The name, the label and the description of each column.
fn columns(plan: &CompiledPlan) -> Vec<(&str, &str, &str)> {
    plan.facts
        .columns
        .iter()
        .map(|column| {
            (
                column.name.as_str(),
                column.label.as_str(),
                column.description.as_str(),
            )
        })
        .collect()
}

#[test]
fn rcp_2_6a_aud_3_1b_a_dimension_and_a_metric_have_their_reference_and_meaning() {
    let plan = wide(
        &json!(["orders.status"]),
        &json!([{"metric": "total_amount", "alias": "t"}]),
        &json!({}),
    );
    assert_eq!(plan.facts.dimensions, ["ORDERS.STATUS"]);
    assert_eq!(plan.facts.metrics, ["TOTAL_AMOUNT"]);
    assert_eq!(
        columns(&plan),
        [
            ("status", "Status", "The state of the order"),
            ("t", "", "The sum of the order amounts"),
        ]
    );
}

#[test]
fn rcp_2_6a_aud_3_1b_a_time_grain_and_a_derived_metric_keep_their_own_element() {
    let plan = wide(
        &json!([{"field": "orders.ordered_on", "alias": "month"}]),
        &json!(["average_amount"]),
        &json!({"time_grains": [{"dimension": "orders.ordered_on", "grain": "month"}]}),
    );
    assert_eq!(plan.facts.dimensions, ["ORDERS.ORDERED_ON"]);
    assert_eq!(plan.facts.metrics, ["AVERAGE_AMOUNT"]);
    assert_eq!(
        columns(&plan),
        [
            ("month", "Order day", "The day of the order"),
            ("average_amount", "", "Amount per order"),
        ]
    );
}

#[test]
fn rcp_2_6a_aud_3_1b_an_alias_equal_to_another_element_decides_nothing() {
    let plan = wide(
        &json!([{"field": "orders.\"STATUS\"", "alias": "region"}]),
        &json!([{"metric": "Total_Amount", "alias": "order_count"},
               {"metric": "order_count", "alias": "total_cost"}]),
        &json!({}),
    );
    assert_eq!(plan.facts.dimensions, ["ORDERS.STATUS"]);
    assert_eq!(plan.facts.metrics, ["TOTAL_AMOUNT", "ORDER_COUNT"]);
    assert_eq!(
        columns(&plan),
        [
            ("region", "Status", "The state of the order"),
            ("order_count", "", "The sum of the order amounts"),
            ("total_cost", "", "The number of orders"),
        ]
    );
}

#[test]
fn rcp_2_6a_aud_3_1b_a_temporal_relationship_and_a_row_policy_name_nothing() {
    let plan = wide(
        &json!(["customers.segment", "orders.region"]),
        &json!(["total_amount"]),
        &json!({}),
    );
    let document: Value = serde_json::from_slice(plan.document.bytes()).unwrap();
    let read = document["lineage"][0]["model_inputs"].to_string();
    assert!(read.contains("CUSTOMERS.VALID_FROM"), "{read}");
    assert!(
        document["lineage"][1]["security_policies"]
            .to_string()
            .contains("OWN_REGION")
    );
    assert_eq!(
        plan.facts.dimensions,
        ["CUSTOMERS.SEGMENT", "ORDERS.REGION"]
    );
    assert_eq!(
        columns(&plan)[..2],
        [
            ("segment", "Segment", "The segment at the time of the order"),
            ("region", "", ""),
        ]
    );
}

#[test]
fn rcp_2_6a_aud_3_1b_a_rank_has_no_meaning_and_is_in_neither_list() {
    let plan = wide(
        &json!(["orders.status"]),
        &json!(["total_amount"]),
        &json!({"rankings": [{"output": "place", "method": "rank", "order_by":
            [{"output": "total_amount", "direction": "desc", "nulls": "last"}]}]}),
    );
    assert_eq!(plan.facts.dimensions, ["ORDERS.STATUS"]);
    assert_eq!(plan.facts.metrics, ["TOTAL_AMOUNT"]);
    assert_eq!(columns(&plan)[2], ("place", "", ""));
}

#[test]
fn rcp_2_6a_aud_3_1b_the_sql_form_names_the_covering_element_without_its_meaning() {
    let plan = sql(
        "SELECT status, UPPER(region) AS r, AGG(total_amount) / 100 AS t, \
         AGG(average_amount) AS a FROM shop.orders GROUP BY ALL",
    );
    assert_eq!(plan.facts.dimensions, ["ORDERS.STATUS", "ORDERS.REGION"]);
    assert_eq!(plan.facts.metrics, ["TOTAL_AMOUNT", "AVERAGE_AMOUNT"]);
    assert_eq!(
        columns(&plan),
        [
            ("status", "", ""),
            ("r", "", ""),
            ("t", "", ""),
            ("a", "", "")
        ]
    );
}

#[test]
fn rcp_2_6a_aud_3_1b_a_sql_column_over_several_elements_keeps_its_name() {
    let plan = sql("SELECT status, CONCAT(status, region) AS place, \
         AGG(total_amount) / AGG(order_count) AS ratio FROM shop.orders GROUP BY ALL");
    assert_eq!(plan.facts.dimensions, ["ORDERS.STATUS", "place"]);
    assert_eq!(plan.facts.metrics, ["ratio"]);
    assert_eq!(columns(&plan)[1..], [("place", "", ""), ("ratio", "", "")]);
}

#[test]
fn aud_3_1b_the_relationship_of_a_sql_join_names_nothing() {
    let plan = sql(
        "SELECT s.city, AGG(o.total_amount) AS t FROM shop.orders AS o \
         JOIN shop.stores AS s ON o.store_id = s.store_id GROUP BY ALL",
    );
    let document: Value = serde_json::from_slice(plan.document.bytes()).unwrap();
    for entry in document["lineage"].as_array().unwrap() {
        let read = entry["model_inputs"].to_string();
        assert!(read.contains("relationship:ORDER_STORE"), "{read}");
    }
    assert_eq!(plan.facts.dimensions, ["STORES.CITY"]);
    assert_eq!(plan.facts.metrics, ["TOTAL_AMOUNT"]);
}

#[test]
fn rcp_2_6_aud_3_1b_a_hidden_element_never_gives_its_name_or_meaning() {
    let metrics = json!([{"metric": "total_amount", "alias": "total_cost"}]);
    let wide = wide(&json!(["orders.status"]), &metrics, &json!({}));
    let sql = sql("SELECT AGG(total_amount) / AGG(order_count) AS total_cost FROM shop.orders");
    assert_eq!(wide.facts.metrics, ["TOTAL_AMOUNT"]);
    assert_eq!(sql.facts.metrics, ["total_cost"]);
    for plan in [&wide, &sql] {
        let facts = format!(
            "{:?} {:?} {:?}",
            plan.facts.columns, plan.facts.metrics, plan.facts.dimensions
        );
        for hidden in ["TOTAL_COST", "ORDERS.COST", "Secret"] {
            assert!(!facts.contains(hidden), "{hidden}: {facts}");
        }
    }
}

#[test]
fn aud_3_1b_the_alias_changes_the_name_of_the_column_and_not_what_was_asked() {
    let plan = |alias: &str| {
        let metrics = json!([{"metric": "total_amount", "alias": alias}]);
        wide(&json!([]), &metrics, &json!({}))
    };
    let (first, second) = (plan("a"), plan("b"));
    assert_eq!(first.facts.metrics, second.facts.metrics);
    for plan in [first, second] {
        let document: Value = serde_json::from_slice(plan.document.bytes()).unwrap();
        assert_eq!(plan.facts.plan_hash, document["cache_key"]["plan_hash"]);
        assert_eq!(plan.facts.cache_key, document["cache_key"]["key"]);
    }
}
