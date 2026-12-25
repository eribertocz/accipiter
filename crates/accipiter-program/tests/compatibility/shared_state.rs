//! What a replica of the previous version and one of the branch share besides the receipts, the
//! models and the chains (ADM-8.3): the sessions, and the audit log with the
//! records of the discover functions and of the cache, which the previous version does not have.

use serde_json::{Value, json};

use super::http::{Answer, QUESTION, send, token};
use super::replica::Replica;

/// The scopes of the user of the test.
const USER: [&str; 2] = ["accipiter:query", "accipiter:discover"];

/// The scopes of the auditor of the test.
const AUDITOR: [&str; 1] = ["accipiter:audit"];

/// The answer of `replica` to `body` at `path`, with a token of `scopes`.
fn post(replica: &Replica, path: &str, scopes: &[&str], body: &Value) -> Answer {
    let token = token(replica.address, scopes);
    let body = body.to_string();
    send(replica.address, "POST", path, Some(&token), Some(&body))
}

/// As [`post`], when it answers 200.
fn accepted(replica: &Replica, path: &str, scopes: &[&str], body: &Value) -> Answer {
    let answer = post(replica, path, scopes, body);
    let name = replica.name;
    assert_eq!(answer.status, 200, "{name} {path}: {}", answer.text());
    answer
}

/// Asserts that each replica answers a query with the ticket of a session that the other opened.
pub fn assert_sessions_shared(previous: &Replica, current: &Replica) {
    for (opens, asks) in [(previous, current), (current, previous)] {
        let user = token(opens.address, &USER);
        let opened = send(opens.address, "POST", "/v1/sessions", Some(&user), None);
        assert_eq!(opened.status, 200, "{}: {}", opens.name, opened.text());
        let mut question: Value = serde_json::from_str(QUESTION).unwrap();
        // The session gives the reference time.
        question.as_object_mut().unwrap().remove("reference_time");
        question["session"] = opened.json()["ticket"].clone();
        accepted(asks, "/v1/query", &USER, &question);
    }
}

/// The range of the reads of the audit log: every record of the durable place.
fn every_record() -> Value {
    json!({ "from": "2000-01-01T00:00:00Z", "to": "2100-01-01T00:00:00Z" })
}

/// Every record of `kind` that `reader` finds, page by page (AUD-8.1a).
fn records_found(reader: &Replica, kind: &str) -> Vec<Value> {
    let mut search = every_record();
    search["kind"] = json!(kind);
    search["limit"] = json!(500);
    let mut found = Vec::new();
    loop {
        let page = accepted(reader, "/v1/audit/search", &AUDITOR, &search).json();
        found.extend(page["records"].as_array().unwrap().iter().cloned());
        if page["next_cursor"].is_null() {
            return found;
        }
        search["cursor"] = page["next_cursor"].clone();
    }
}

/// Asserts that `records`, which `reader` found, hold those of `phases` of `request_id`.
fn assert_found(reader: &Replica, records: &[Value], request_id: &str, phases: &[&str]) {
    for phase in phases {
        let is_named =
            |record: &&Value| record["phase"] == *phase && record.to_string().contains(request_id);
        assert!(
            records.iter().any(|record| is_named(&record)),
            "{} finds the {phase} record of {request_id}",
            reader.name
        );
    }
}

/// Asserts that each version finds the records that the other writes for the discover functions,
/// and that both verify the whole audit log.
pub fn assert_discover_records_read(previous: &Replica, current: &Replica) {
    let values = json!({ "field": "ORDERS.STATUS" }).to_string();
    let text = json!({ "text": "open" }).to_string();
    // A function that reads no data has only the record of its end. So has a search by value: each
    // list it reads is a request of its own.
    let functions = [
        ("GET", "/v1/catalog", None, &["end"][..]),
        (
            "POST",
            "/v1/values",
            Some(values.as_str()),
            &["start", "end"],
        ),
        ("POST", "/v1/catalog/search", Some(text.as_str()), &["end"]),
        ("POST", "/v1/values/search", Some(text.as_str()), &["end"]),
    ];
    for (writer, reader) in [(previous, current), (current, previous)] {
        let mut asked = Vec::new();
        for (method, path, body, phases) in functions {
            let user = token(writer.address, &USER);
            let answer = send(writer.address, method, path, Some(&user), body);
            let name = writer.name;
            assert_eq!(answer.status, 200, "{name} {path}: {}", answer.text());
            let request_id = answer.header("accipiter-request-id").unwrap().to_owned();
            asked.push((request_id, phases));
        }
        let records = records_found(reader, "request");
        for (request_id, phases) in &asked {
            assert_found(reader, &records, request_id, phases);
        }
    }
    assert_audit_log_intact(&[previous, current]);
}

/// Asserts that `reader` finds the records of the purge `mark` and of the withdrawal of the
/// publication `withdrawn` (CCH-6.4, CCH-7.2).
pub fn assert_cache_records_found(reader: &Replica, mark: u64, withdrawn: &str) {
    let purges = records_found(reader, "admin");
    assert!(
        purges
            .iter()
            .any(|record| record["outcome"]["mark"] == mark),
        "{} finds the purge {mark}",
        reader.name
    );
    let withdrawals = records_found(reader, "system");
    assert!(
        withdrawals.iter().any(|record| {
            let asked = &record["asked"];
            asked["action"] == "cache_publication_withdrawn" && asked["manifest_id"] == withdrawn
        }),
        "{} finds the withdrawal",
        reader.name
    );
}

/// Asserts that each of `replicas` finds the whole audit log intact (AUD-8.3).
pub fn assert_audit_log_intact(replicas: &[&Replica]) {
    for replica in replicas {
        let verified = accepted(replica, "/v1/audit/verify", &AUDITOR, &every_record());
        let status = verified.json()["status"].clone();
        assert_eq!(status, "intact", "{}: {}", replica.name, verified.text());
    }
}
