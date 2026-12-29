//! What the tests of the questions of Menura 1.8.0 compile: an invented model, its catalog, its
//! personal columns and its reader.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, AskedFilter, CatalogDocuments, CompileFailure, CompileRequest,
    CompiledPlan, Compiler, Identity, IssuerId, Lane, ManifestId, ModelVersion, PersonalColumns,
    PlanDetail, Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::{Value, json};

const MODEL: &str = include_str!("model.yaml");

fn relation(source: &str, columns: &[(&str, bool)]) -> Value {
    let columns: Vec<Value> = columns
        .iter()
        .map(|(name, is_text)| {
            let (logical_type, physical_type) = if *is_text {
                (json!({"kind": "text"}), "VARCHAR")
            } else {
                let integer = json!({"kind": "integer", "bits": 32, "signed": true});
                (integer, "INTEGER")
            };
            json!({"name": name, "logical_type": logical_type, "physical_type": physical_type,
                   "nullable": false})
        })
        .collect();
    json!({"source": source, "columns": columns})
}

fn catalog() -> CatalogDocuments {
    let id = |snapshot: &str| json!({"origin": "test:crm", "snapshot": snapshot});
    let schema = json!({
        "contract": "menura.catalog_schema",
        "contract_version": "1.1.0",
        "document_id": id("1"),
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": [
            relation("crm.customers", &[("customer_id", false), ("store_id", false),
                ("zone", true), ("email", true), ("score", false), ("secret", false)]),
            relation("crm.stores", &[("store_id", false), ("city", true)]),
        ]
    });
    let version =
        |source: &str| json!({"source": source, "row_count_estimate": 3, "version": id("1")});
    let state = json!({
        "contract": "menura.catalog_state",
        "contract_version": "1.1.0",
        "document_id": id("state-1"),
        "schema_document_id": id("1"),
        "relations": [version("crm.customers"), version("crm.stores")]
    });
    CatalogDocuments::new(
        serde_json::to_vec(&schema).unwrap(),
        serde_json::to_vec(&state).unwrap(),
    )
}

/// The publication, whose personal columns are `email` and, when `stores_known` does not hold,
/// what the manifest does not say of `crm.stores` (AUD-4.9).
fn publication(stores_known: bool) -> AdoptedPublication {
    let mut columns = PersonalColumns::new();
    columns.add_table("crm.customers", ["email".to_owned()]);
    if stores_known {
        columns.add_table("crm.stores", []);
    }
    AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog(),
    )
    .with_personal_columns(columns)
}

fn reader() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::from([("zone".to_owned(), json!("West"))]),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

/// What the compiler gives of a question.
pub struct Compiled {
    pub plan: CompiledPlan,
    /// The Menura document of the plan.
    pub document: Value,
    pub filters: Vec<AskedFilter>,
    pub detail: PlanDetail,
}

/// `question`, compiled for the reader over the publication of `stores_known`.
fn compile(question: &RequestForm, stores_known: bool) -> Result<Compiled, CompileFailure> {
    let model = ActiveModel::new(
        ModelVersion::new(&"e".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        MODEL.as_bytes().to_vec(),
    );
    let (publication, identity) = (publication(stores_known), reader());
    let request = CompileRequest {
        model: &model,
        publication: &publication,
        question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity: &identity,
    };
    let compiler = SemanticCompiler::new();
    let plan = compiler.compile(&request)?;
    Ok(Compiled {
        document: serde_json::from_slice(plan.document.bytes()).unwrap(),
        filters: compiler.asked_filters(&request, &plan)?,
        detail: compiler.detail(&request, &plan)?,
        plan,
    })
}

fn sql_form(text: &str) -> RequestForm {
    RequestForm::Sql(text.to_owned().try_into().unwrap())
}

/// The SQL question `text`, which compiles.
pub fn sql(text: &str) -> Compiled {
    compile(&sql_form(text), true).unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

/// As [`sql`], over a manifest that does not list `crm.stores`.
pub fn sql_without_stores(text: &str) -> Compiled {
    compile(&sql_form(text), false).unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

/// The refusal of the SQL question `text`.
pub fn refused(text: &str) -> CompileFailure {
    compile(&sql_form(text), true).err().unwrap()
}

/// The wide-table question of `dimensions` and `metrics` with the member `grouping_sets`.
pub fn grouped(dimensions: &Value, metrics: &Value, grouping_sets: &Value) -> Compiled {
    let data = json!({"namespace": "menura", "version": 1, "grouping_sets": grouping_sets});
    let question = json!({"dimensions": dimensions, "metrics": metrics,
        "nonportable_extensions": [{"vendor_name": "MENURA", "data": data}]});
    let question = RequestForm::Query(question.as_object().unwrap().clone());
    compile(&question, true).unwrap()
}
