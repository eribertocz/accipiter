//! What the program of the branch reads of the audit log that the previous version wrote
//! (ADM-8.3), as an auditor reads it through the API.

use serde_json::{Value, json};

use super::http::{Answer, send, token};
use super::replica::Replica;

/// The scopes of the auditor of the test.
const AUDITOR: [&str; 1] = ["accipiter:audit"];

/// The answer of `replica` to `body` at `path` for the auditor, which is 200.
fn accepted(replica: &Replica, path: &str, body: &Value) -> Answer {
    let auditor = token(replica.address, &AUDITOR);
    let body = body.to_string();
    let answer = send(replica.address, "POST", path, Some(&auditor), Some(&body));
    let name = replica.name;
    assert_eq!(answer.status, 200, "{name} {path}: {}", answer.text());
    answer
}

/// The range of the reads of the audit log: every record of the durable place.
fn every_record() -> Value {
    json!({ "from": "2000-01-01T00:00:00Z", "to": "2100-01-01T00:00:00Z" })
}

/// Every record of a request that `reader` finds, page by page (AUD-8.1a).
fn requests_found(reader: &Replica) -> Vec<Value> {
    let mut search = every_record();
    search["kind"] = json!("request");
    search["limit"] = json!(500);
    let mut found = Vec::new();
    loop {
        let page = accepted(reader, "/v1/audit/search", &search).json();
        found.extend(page["records"].as_array().unwrap().iter().cloned());
        if page["next_cursor"].is_null() {
            return found;
        }
        search["cursor"] = page["next_cursor"].clone();
    }
}

/// Asserts that `reader` finds the start and the end of each of `request_ids`.
pub fn assert_requests_found(reader: &Replica, request_ids: &[&str]) {
    let records = requests_found(reader);
    for request_id in request_ids {
        let named = records
            .iter()
            .filter(|record| record["request_id"] == *request_id);
        let phases: Vec<&Value> = named.map(|record| &record["phase"]).collect();
        assert_eq!(phases, ["start", "end"], "{} of {request_id}", reader.name);
    }
}

/// Asserts that `reader` finds the whole audit log intact (AUD-8.3).
pub fn assert_audit_log_intact(reader: &Replica) {
    let verified = accepted(reader, "/v1/audit/verify", &every_record());
    let status = verified.json()["status"].clone();
    assert_eq!(status, "intact", "{}: {}", reader.name, verified.text());
}
