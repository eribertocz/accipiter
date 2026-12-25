//! The upgrade of the compiler from Menura 1.6.2, that of 0.8.0, to 1.7.0 (RDM-5.3): what a client
//! sees of the list `filters` and of the deprecated `filter` through the real API door, and two
//! replicas that compile with one version each over one shared tier of the cache (CCH-1.2). The
//! coexistence test of ADM-8.3 runs the second with the binaries of 0.8.0.

#![cfg(test)]

mod cache_support;
mod common;
mod discover_support;
mod isolation_support;
mod session_pin_support;
mod shared_tier;

use std::path::PathBuf;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_ports::{
    ActiveModel, AdoptedPublication, CatalogDocuments, Clock as _, CompileRequest, Compiler as _,
    Identity, IssuerId, Lane, ManifestId, ModelVersion, PlanFacts, Scope, Subject, SystemClock,
    UserType, UtcTimestamp,
};
use accipiter_semantic::SemanticCompiler;
use cache_support::{READER, ask, comparable, delivered, id, receipt};
use common::stored_files;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::ISOLATION;
use serde_json::{Value, json};
use session_pin_support::places;
use shared_tier::{Installation, found, store};

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "1f5b3a1a2206236c17aa5cbde71cf989d674043c";

const FILTER: &str = r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 60"}"#;
const FILTERS: &str = r#"{"dimensions": ["orders.order_id"], "filters": ["orders.amount > 60"]}"#;

/// The records of the audit log of `replica` for the request `answer` answered.
fn records_of(replica: &Replica, answer: &Answer) -> Vec<Value> {
    let documents = stored_files(&replica.root).into_iter();
    let documents = documents.filter_map(|(_, bytes)| serde_json::from_slice::<Value>(&bytes).ok());
    let records = documents.flat_map(|document| match document {
        Value::Array(group) => group,
        one => vec![one],
    });
    records
        .filter(|record| record["contract"] == "accipiter.audit_record")
        .filter(|record| record["request_id"] == id(answer))
        .collect()
}

/// The record of `phase` among `records`.
fn phase<'a>(records: &'a [Value], phase: &str) -> &'a Value {
    let mut of_phase = records.iter().filter(|record| record["phase"] == phase);
    of_phase.next().unwrap()
}

#[test]
fn rdm_5_3_filters_of_one_entry_answer_what_filter_answers() {
    let Some(replica) = Replica::start_cached("upgrade-one-filter", &ISOLATION) else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let answers = [FILTER, FILTERS].map(|query| {
        // Both are executed.
        replica.cache.clear();
        ask(&replica, &token, query, "json")
    });
    let [deprecated, list] = &answers;
    assert_ne!(list.json()["rows"].as_array().unwrap().len(), 0);
    assert_eq!(
        delivered(&replica, &token, list),
        delivered(&replica, &token, deprecated)
    );
    let [first, second] = [deprecated, list].map(|answer| receipt(&replica, &token, answer));
    assert_eq!(second["cache"], false);
    assert_eq!(comparable(second), comparable(first));
    let [first, second] = [deprecated, list].map(|answer| records_of(&replica, answer));
    let asked = &phase(&second, "start")["asked"]["filters"];
    assert_eq!(asked[0]["fields"], json!(["ORDERS.AMOUNT"]));
    assert_eq!(asked, &phase(&first, "start")["asked"]["filters"]);
    // They are one question for the cache.
    let hit = ask(&replica, &token, FILTER, "json");
    assert_eq!(receipt(&replica, &token, &hit)["cache"], true);
}

#[test]
fn rdm_5_3_two_filters_answer_the_error_of_the_compiler() {
    let Some(replica) = Replica::start("upgrade-two-filters") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let two = r#"{"dimensions": ["orders.order_id"],
                  "filters": ["orders.amount > 60", "orders.amount < 900"]}"#;
    let absent = r#"{"dimensions": ["orders.absent"]}"#;
    let [refused, other] = [two, absent].map(|query| ask(&replica, &token, query, "json"));
    assert_eq!(refused.status, other.status);
    let [refused, other] = [&refused, &other].map(Answer::json);
    assert_eq!(refused["code"], "E_DEFERRED_MULTIPLE_FILTERS", "{refused}");
    let members = |document: &Value| -> Vec<String> {
        document.as_object().unwrap().keys().cloned().collect()
    };
    assert_eq!(members(&refused), members(&other), "as any other error");
}

#[test]
fn rdm_5_3_the_warning_of_filter_arrives_as_every_warning_and_breaks_no_answer() {
    let Some(replica) = Replica::start("upgrade-warning") else {
        return;
    };
    let token = replica.token(
        "reader-1",
        &["accipiter:query", "accipiter:audit", "accipiter:discover"],
        "NORTH",
    );
    let warned = json!(["WQRY-02"]);
    for (query, expected) in [(FILTER, &warned), (FILTERS, &Value::Null)] {
        let answer = ask(&replica, &token, query, "json");
        assert_eq!(answer.status, 200, "{}", answer.text());
        let records = records_of(&replica, &answer);
        assert_eq!(&phase(&records, "end")["warnings"], expected, "{query}");
        // The levels that show the diagnostic whole show its member `removal`.
        let full = format!("/v1/receipts/{}/full", id(&answer));
        let full = replica.send(&Call::new("GET", &full, Some(&token)));
        assert_eq!(full.status, 200, "{}", full.text());
        let body = format!(
            r#"{{"contract": "accipiter.request", "contract_version": "1.0.0", "query": {query}}}"#
        );
        let explained =
            replica.send(&Call::new("POST", "/v1/explain", Some(&token)).with_body(&body));
        assert_eq!(explained.status, 200, "{}", explained.text());
        for document in [full.json(), explained.json()] {
            let warnings = document["warnings"].as_array().unwrap();
            assert_eq!(warnings.len(), usize::from(query == FILTER), "{document}");
            for warning in warnings {
                assert_eq!(warning["code"], "WQRY-02");
                assert_eq!(warning["removal"], "2.0.0");
            }
        }
    }
}

/// A question on the conformance model `cat-state-valid-001` with the `cache_key` that the command
/// line of Menura 1.6.2 gave it, for the inputs of [`compiled`].
struct Earlier {
    question: &'static str,
    key: &'static str,
    plan_hash: &'static str,
    /// Whether 1.7.0 writes the same plan. In the second question it carries one column less.
    same_plan: bool,
}

const EARLIER: [Earlier; 2] = [
    Earlier {
        question: r#"{"metrics": [{"metric": "total_amount", "alias": "total_amount"}]}"#,
        key: "ae0a698c671f241927dcfcbb4b4bc2bdc052916bd07729ff71f9f2b73dbecf53",
        plan_hash: "699ad6384e01815638eaa9a0ea35c38a3df51ac62b8a4ac61c1aaec3134e6844",
        same_plan: true,
    },
    Earlier {
        question: r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 5"}"#,
        key: "b796b0d93c50700f62f8a9e130a8420d13117e7e170ea5c9a80d4c083b30d634",
        plan_hash: "fd45d9bc2360a29c586e57e8c4e63bfa66ff8c12e6b07c21a1159c3ed7365cf2",
        same_plan: false,
    },
];

/// The facts of the plan of `question` with the compiler of this build; `None` when the upstream
/// data is absent outside CI.
fn compiled(question: &str) -> Option<PlanFacts> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models/cat-state-valid-001");
    if !directory.is_dir() {
        assert!(std::env::var_os("CI").is_none(), "run `just upstream`");
        println!("skip: the Menura conformance data is absent; run `just upstream`");
        return None;
    }
    let read = |name: &str| std::fs::read(directory.join(name)).unwrap();
    let start = UtcTimestamp::from_unix_nanoseconds(0);
    let version = ModelVersion::new(&"a".repeat(64)).unwrap();
    let model = ActiveModel::new(version, start, read("model.yaml"));
    let documents = CatalogDocuments::new(read("catalog-schema.json"), read("catalog-state.json"));
    let manifest = ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap();
    let identity = Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: [Scope::Query].into(),
        roles: ["analyst".to_owned()].into(),
        attributes: [].into(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    };
    let request = CompileRequest {
        model: &model,
        publication: &AdoptedPublication::new(manifest, start, documents),
        question: &RequestForm::Query(serde_json::from_str(question).unwrap()),
        time_zone: "UTC",
        reference_time: "2026-11-15T12:00:00Z",
        identity: &identity,
    };
    Some(SemanticCompiler::new().compile(&request).unwrap().facts)
}

#[test]
fn cch_1_2_replicas_of_two_compilers_share_a_result_only_when_their_plans_are_one() {
    let root = std::env::temp_dir().join(format!("accipiter-upgrade-{}", std::process::id()));
    let places = places(&root);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(async {
        for earlier in EARLIER {
            let Some(facts) = compiled(earlier.question) else {
                return;
            };
            let (later_key, same_plan) = (facts.cache_key.as_str(), earlier.same_plan);
            assert_eq!(facts.plan_hash == earlier.plan_hash, same_plan);
            assert_eq!(later_key == earlier.key, same_plan);
            // Each finds the result of the other exactly when it would have written that plan.
            for (writes, reads) in [(earlier.key, later_key), (later_key, earlier.key)] {
                let now = SystemClock::new().now_utc();
                let installation = Installation::over(&[places; 3], now).await;
                let replica = |number| installation.replica(shared_tier::Replica::number(number));
                store(&replica(0), writes, 1_000);
                installation.wait_for(1).await;
                let expected = same_plan.then_some(1_000);
                assert_eq!(found(&replica(1), reads).await, expected);
            }
        }
    });
    let _ = std::fs::remove_dir_all(root);
}
