//! What the detailed levels of a receipt show of a plan, through the real compiler, on the
//! Menura conformance model `cat-state-valid-001` (RCP-6.4a, RCP-6.5a): the SQL, the parameters
//! and their logical types, and `lineage`, `explanation` and `warnings` as the plan has them.

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, CompileFailure, CompileRequest, CompiledPlan, Compiler, Identity, IssuerId, Lane,
    ModelVersion, PlanDocument, PublicationState, Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::Value;

const MODEL: &str = "cat-state-valid-001";

fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

#[test]
fn rcp_6_4a_rcp_6_5a_the_detail_is_the_plan_unchanged() {
    let (Some(content), Some(PublicationState::Adopted(publication))) =
        (common::model(MODEL), common::publication(MODEL))
    else {
        return;
    };
    let model = ActiveModel::new(
        ModelVersion::new(&"a".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        content,
    );
    let question = serde_json::json!({"dimensions": ["orders.status"],
        "metrics": [{"metric": "total_amount", "alias": "total_amount"}]});
    let question = RequestForm::Query(question.as_object().unwrap().clone());
    let identity = identity();
    let request = CompileRequest {
        model: &model,
        publication: &publication,
        question: &question,
        time_zone: "America/La_Paz",
        reference_time: "2026-11-15T12:00:00-04:00",
        identity: &identity,
    };
    let compiler = SemanticCompiler::new();
    let plan = compiler.compile(&request).unwrap();
    let detail = compiler.detail(&request, &plan).unwrap();
    let document: Value = serde_json::from_slice(plan.document.bytes()).unwrap();
    assert_eq!(detail.sql, document["sql"].as_str().unwrap());
    assert_eq!(detail.lineage, document["lineage"]);
    assert_eq!(detail.explanation, document["explanation"]);
    assert_eq!(detail.warnings, document["warnings"]);
    let parameters = document["parameters"].as_array().unwrap();
    assert_eq!(detail.parameters.len(), parameters.len());
    for (parameter, written) in detail.parameters.iter().zip(parameters) {
        assert_eq!(Value::from(parameter.position), written["position"]);
        assert_eq!(parameter.logical_type, written["logical_type"]);
    }
    assert!(!format!("{detail:?}").contains("SELECT"));
    assert_eq!(
        compiler.producer().as_deref(),
        Some(plan.facts.producer.as_str()),
        "RCP-5.2: the producer is known without compiling"
    );
    let broken = CompiledPlan {
        document: PlanDocument::new(br#"{"sql": "SELECT 1"}"#.to_vec()),
        facts: plan.facts.clone(),
    };
    assert_eq!(
        compiler.detail(&request, &broken),
        Err(CompileFailure::Internal)
    );
}
