//! What the compiler states of the versions of the data a plan reads, on conformance models of
//! Menura: the relations its cache key covers and the bases of its summaries (CCH-2.1, CCH-2.4c).

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, CompileRequest, Compiler, Identity,
    IssuerId, Lane, ManifestId, ModelVersion, PlanVersions, PublicationState, Scope, Subject,
    UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use serde_json::{Value, json};

/// A model with two summaries of `shop.orders`.
const SUMMARIES: &str = "e5-summary-selection";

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

/// The question of the metric `total_amount`.
fn total_amount() -> Value {
    json!({"metrics": [{"metric": "total_amount", "alias": "total_amount"}]})
}

/// What the plan of `question` on `model` over `publication` states, and whether it read a
/// summary.
fn versions(
    model: &str,
    publication: &AdoptedPublication,
    question: &Value,
) -> Option<(PlanVersions, bool)> {
    let version = ModelVersion::new(&"a".repeat(64)).unwrap();
    let opened = UtcTimestamp::from_unix_nanoseconds(0);
    let model = ActiveModel::new(version, opened, common::model(model)?);
    let question = RequestForm::Query(question.as_object().unwrap().clone());
    let identity = identity();
    let request = CompileRequest {
        model: &model,
        publication,
        question: &question,
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00-04:00",
        identity: &identity,
    };
    let compiler = SemanticCompiler::new();
    let plan = compiler.compile(&request).unwrap();
    let document: Value = serde_json::from_slice(plan.document.bytes()).unwrap();
    let mut lineage = document["lineage"].as_array().unwrap().iter();
    let summary = lineage.any(|entry| !entry["summary"].is_null());
    let versions = common::block_on(compiler.versions(&request, &plan));
    Some((versions, summary))
}

fn publication(model: &str) -> Option<AdoptedPublication> {
    match common::publication(model)? {
        PublicationState::Adopted(publication) => Some(publication),
        PublicationState::None => None,
    }
}

/// The relations `names`.
fn known(names: &[&str]) -> PlanVersions {
    PlanVersions::Known {
        relations: Some(names.iter().map(|name| (*name).to_owned()).collect()),
    }
}

#[test]
fn cch_2_4c_a_plan_over_a_summary_also_states_its_base() {
    let Some(publication) = publication(SUMMARIES) else {
        return;
    };
    let (versions, summary) = versions(SUMMARIES, &publication, &total_amount()).unwrap();
    assert!(summary, "the plan reads a summary");
    assert_eq!(
        versions,
        known(&["shop.orders", "shop.orders_by_region_month"])
    );
}

#[test]
fn cch_2_4c_a_plan_without_a_summary_states_what_it_reads() {
    let Some(publication) = publication(SUMMARIES) else {
        return;
    };
    let question = json!({"dimensions": ["orders.order_date"],
        "metrics": [{"metric": "total_amount", "alias": "total_amount"}]});
    let (versions, summary) = versions(SUMMARIES, &publication, &question).unwrap();
    assert!(!summary, "the days are not in a summary");
    assert_eq!(versions, known(&["shop.orders"]));
}

#[test]
fn cch_2_1_a_plan_whose_data_versions_are_null_states_none() {
    let Some(schema) = common::file(SUMMARIES, "catalog-schema.json") else {
        return;
    };
    let state = common::file(SUMMARIES, "catalog-state.json").unwrap();
    let mut state: Value = serde_json::from_slice(&state).unwrap();
    // A state that names no relation gives none of them a version.
    state["relations"] = json!([]);
    let publication = AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(common::NOW),
        CatalogDocuments::new(schema, serde_json::to_vec(&state).unwrap()),
    );
    let (versions, _) = versions(SUMMARIES, &publication, &total_amount()).unwrap();
    assert_eq!(versions, PlanVersions::Unknown);
}
