//! What a client sees of the list `filters` and of the deprecated `filter` of a question, through
//! the real API door (RDM-5.3).

#![cfg(test)]

mod cache_support;
mod common;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use cache_support::{READER, ask, comparable, delivered, id, receipt};
use common::stored_files;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::ISOLATION;
use serde_json::{Value, json};

const FILTER: &str = r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 60"}"#;
const FILTERS: &str = r#"{"dimensions": ["orders.order_id"], "filters": ["orders.amount > 60"]}"#;

/// The records of the audit log of `replica` for the request `answer` answered.
fn records_of(replica: &Replica, answer: &Answer) -> Vec<Value> {
    let documents = stored_files(&replica.root).into_iter();
    let documents =
        documents.filter_map(|(_, bytes)| serde_json::from_slice::<Vec<Value>>(&bytes).ok());
    documents
        .flatten()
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
