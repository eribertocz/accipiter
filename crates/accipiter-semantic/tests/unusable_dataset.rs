//! A dataset whose row policy reads a field that cannot be used is a dataset that cannot be used
//! (Menura E0-4.2a): what the compiler of Accipiter answers for it, with the conformance model of
//! Menura (TST-3.5). Without the model the tests skip with one line, or fail when `CI` is set.

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, CompileDiagnostic, CompileFailure,
    CompileRequest, CompiledPlan, Compiler, Identity, IssuerId, Lane, ManifestId, ModelVersion,
    Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use common::file;
use serde_json::{Value, json};

const MODEL: &str = "e0-row-policy-unusable-field";

/// The message of REC-6.4a.
const MESSAGE: &str = "The model marks a requested element unusable; Menura states the cause in \
    its load warnings when it loads the model";

/// A catalog state without any version, which Menura admits beside the schema of the model.
fn catalog() -> Option<CatalogDocuments> {
    let schema = file(MODEL, "catalog-schema.json")?;
    let read: Value = serde_json::from_slice(&schema).unwrap();
    let relations = read["relations"].as_array().unwrap().iter();
    let relations: Vec<Value> = relations
        .map(|relation| {
            json!({"source": relation["source"], "row_count_estimate": 1,
                   "version": {"origin": "test", "snapshot": "1"}})
        })
        .collect();
    let state = json!({"contract": "menura.catalog_state", "contract_version": "1.1.0",
        "document_id": {"origin": "test", "snapshot": "1"},
        "schema_document_id": read["document_id"], "relations": relations});
    Some(CatalogDocuments::new(
        schema,
        serde_json::to_vec(&state).unwrap(),
    ))
}

fn identity(role: &str) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from([role.to_owned()]),
        attributes: BTreeMap::from([("region".to_owned(), json!("NORTH"))]),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

/// What the compiler answers to `question` for a user of `role`, or `None` without the model.
fn compile(question: &RequestForm, role: &str) -> Option<Result<CompiledPlan, CompileFailure>> {
    let model = ActiveModel::new(
        ModelVersion::new(&"e".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        file(MODEL, "model.yaml")?,
    );
    let publication = AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog()?,
    );
    let identity = identity(role);
    Some(SemanticCompiler::new().compile(&CompileRequest {
        model: &model,
        publication: &publication,
        question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity: &identity,
    }))
}

fn wide(question: &Value) -> RequestForm {
    RequestForm::Query(question.as_object().unwrap().clone())
}

fn sql(text: &str) -> RequestForm {
    RequestForm::Sql(text.to_owned().try_into().unwrap())
}

/// The only diagnostic of the refusal `answer`.
fn diagnostic(answer: Result<CompiledPlan, CompileFailure>) -> CompileDiagnostic {
    let Some(CompileFailure::Rejected { diagnostics, .. }) = answer.err() else {
        panic!("not a refusal of the compiler");
    };
    let [diagnostic] = <[_; 1]>::try_from(diagnostics).unwrap();
    diagnostic
}

#[test]
fn rec_6_4a_what_reaches_a_dataset_with_an_unusable_policy_cannot_be_used() {
    let questions = [
        wide(&json!({"dimensions": ["customers.tier"]})),
        // Its dataset has no policy, and reaches the one that has it.
        wide(&json!({"metrics": ["order_total"]})),
        sql("SELECT tier FROM unusable_policy_field.customers"),
        sql("WITH c AS (SELECT tier FROM unusable_policy_field.customers) SELECT tier FROM c"),
    ];
    for question in &questions {
        let Some(answer) = compile(question, "analyst") else {
            return;
        };
        let diagnostic = diagnostic(answer);
        assert_eq!(diagnostic.code, "E0H-01");
        assert_eq!(diagnostic.message, MESSAGE);
        assert!(diagnostic.location.is_some());
    }
    let other = compile(&wide(&json!({"metrics": ["store_count"]})), "analyst").unwrap();
    assert!(other.is_ok(), "what does not reach it is still used");
}

#[test]
fn rec_6_4_an_unusable_dataset_that_the_user_does_not_see_does_not_exist() {
    let ask = |field: &str| compile(&wide(&json!({"dimensions": [field]})), "visitor");
    let Some(unusable) = ask("customers.tier") else {
        return;
    };
    let absent = diagnostic(ask("customers.absent").unwrap());
    let unusable = diagnostic(unusable);
    assert_eq!(unusable.code, "E_NAME_NOT_FOUND");
    let as_absent = |text: &str| text.replace("tier", "absent");
    assert_eq!(as_absent(&unusable.message), absent.message);
}

#[test]
fn rec_6_4_every_other_diagnostic_goes_with_the_message_of_menura() {
    let ask = |question: &Value| compile(&wide(question), "analyst");
    let Some(unusable_field) = ask(&json!({"dimensions": ["customers.region"]})) else {
        return;
    };
    let absent = ask(&json!({"dimensions": ["stores.absent"]})).unwrap();
    for (answer, code, message) in [
        (
            unusable_field,
            "E0D-03",
            "`customers.region` cannot be used: the model marks it unusable (E0D-03); see the \
             load warnings of the model",
        ),
        (
            absent,
            "E_NAME_NOT_FOUND",
            "`stores.absent` does not name a field or metric of the model; check the name and \
             how it is written",
        ),
    ] {
        let diagnostic = diagnostic(answer);
        assert_eq!((&*diagnostic.code, &*diagnostic.message), (code, message));
    }
}
