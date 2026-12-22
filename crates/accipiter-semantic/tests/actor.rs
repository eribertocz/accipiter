//! The actor of a request through the real compiler, on the Menura conformance model
//! `cat-state-valid-001` (IDN-8.2): it changes neither the plan, nor the limits of visible rows,
//! nor the cache key. That it is the compile option `actor` is tested next to the compiler.

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, CompileRequest, CompiledPlan, Compiler, Identity, IssuerId, Lane, ModelVersion,
    PublicationState, Scope, Subject, UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;

const MODEL: &str = "cat-state-valid-001";

fn identity(actor: Option<&str>) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: actor.map(str::to_owned),
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

fn compile(
    model: &ActiveModel,
    publication: &PublicationState,
    actor: Option<&str>,
) -> CompiledPlan {
    let PublicationState::Adopted(publication) = publication else {
        panic!("the test publication is adopted");
    };
    let question = serde_json::json!({"dimensions": ["orders.status"],
        "metrics": [{"metric": "total_amount", "alias": "total_amount"}]});
    let question = RequestForm::Query(question.as_object().unwrap().clone());
    SemanticCompiler::new()
        .compile(&CompileRequest {
            model,
            publication,
            question: &question,
            time_zone: "America/La_Paz",
            reference_time: "2026-11-15T12:00:00-04:00",
            identity: &identity(actor),
        })
        .unwrap()
}

#[test]
fn idn_8_2_the_actor_changes_no_plan_limit_of_rows_or_cache_key() {
    let (Some(content), Some(publication)) = (common::model(MODEL), common::publication(MODEL))
    else {
        return;
    };
    let model = ActiveModel::new(
        ModelVersion::new(&"a".repeat(64)).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        content,
    );
    let plans: Vec<CompiledPlan> = [None, Some("portal"), Some("agent-1")]
        .into_iter()
        .map(|actor| compile(&model, &publication, actor))
        .collect();
    for plan in &plans[1..] {
        assert_eq!(plan.document.bytes(), plans[0].document.bytes());
        assert_eq!(plan.facts.plan_hash, plans[0].facts.plan_hash);
        assert_eq!(plan.facts.cache_key, plans[0].facts.cache_key);
        assert_eq!(plan.facts.limits, plans[0].facts.limits);
        assert_eq!(plan.facts.tables_read, plans[0].facts.tables_read);
        assert_eq!(plan.facts.result_schema, plans[0].facts.result_schema);
    }
}
