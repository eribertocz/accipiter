//! The check `parity` (TST-2.6): the same request through the API door and through the MCP door of
//! one replica gives the same values, the same fingerprint and the same rejection.
//!
//! A test of the repository and not a set of cases of `conformance/`: the runner of the suite
//! runs no case yet. The SQL door joins it in the version that brings it.

#![cfg(test)]

mod both_doors;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use both_doors::fixture::DOORS;
use both_doors::{READER, User, payload, replica_over};
use serde_json::{Value, json};

/// The requests that have a result: the same members at both doors.
fn answered() -> Vec<Value> {
    let every = json!([
        "SAMPLES.SAMPLE_ID",
        "SAMPLES.REGION",
        "SAMPLES.BIG",
        "SAMPLES.HUGE",
        "SAMPLES.AMOUNT",
        "SAMPLES.RATIO",
        "SAMPLES.LABEL",
        "SAMPLES.DAY",
    ]);
    let first = "SAMPLES.SAMPLE_ID";
    vec![
        json!({"query": {"dimensions": every}}),
        json!({"query": {"metrics": ["TOTAL_AMOUNT", "SAMPLE_COUNT"]}}),
        json!({"query": {"dimensions": ["SAMPLES.DAY"], "metrics": ["TOTAL_AMOUNT"]}}),
        json!({"query": {"dimensions": [first], "filters": ["SAMPLES.AMOUNT > 1"]}}),
        // No row: another region, which the row policy hides.
        json!({"query": {"dimensions": [first], "filters": ["SAMPLES.REGION = 'SOUTH'"]}}),
        json!({"sql": "SELECT sample_id, amount FROM doors_model.samples WHERE big > 0"}),
        json!({"sql": "SELECT sample_id, label FROM doors_model.samples ORDER BY sample_id, label LIMIT 2"}),
        json!({"query": {"dimensions": [first]}, "time_zone": "America/La_Paz",
               "reference_time": "2026-11-28T10:00:00Z"}),
    ]
}

/// The requests that are refused, with the start of the code of each one.
fn refused() -> Vec<(Value, &'static str)> {
    let first = json!({"dimensions": ["SAMPLES.SAMPLE_ID"]});
    vec![
        (json!({}), "ACC_REC_QUERY_OR_SQL"),
        (
            json!({"query": first, "sql": "SELECT 1"}),
            "ACC_REC_QUERY_OR_SQL",
        ),
        (
            json!({"query": first, "reference_time": "today"}),
            "ACC_REC_REQUEST_MALFORMED",
        ),
        (
            json!({"query": first, "session": "not-a-ticket"}),
            "ACC_SES_TICKET_INVALID",
        ),
        // What Menura refuses: an unknown field, a dataset of another role, and SQL that is not.
        (
            json!({"query": {"dimensions": ["SAMPLES.NONE"]}}),
            "E_NAME_NOT_FOUND",
        ),
        (
            json!({"query": {"dimensions": ["PAYROLL.PAYROLL_ID"]}}),
            "E_NAME_NOT_FOUND",
        ),
        (
            json!({"sql": "SELECT payroll_id FROM doors_model.payroll"}),
            "",
        ),
        (json!({"sql": "DELETE FROM doors_model.samples"}), ""),
    ]
}

/// The rows of `document`, sorted unless the question `asked` says their order.
fn rows(document: &Value, asked: &Value) -> Vec<String> {
    let rows = document["rows"].as_array().unwrap();
    let mut rows: Vec<_> = rows.iter().map(Value::to_string).collect();
    if !asked.to_string().contains("ORDER BY") {
        rows.sort_unstable();
    }
    rows
}

/// What each door answers to the request `asked`, the API door first.
fn at_both_doors(user: &User, asked: &Value) -> [Value; 2] {
    let mut body = asked.clone();
    body["contract"] = json!("accipiter.request");
    body["contract_version"] = json!("1.0.0");
    body["result_format"] = json!("json");
    let by_api = user.api("POST", "/v1/query", None, Some(&body));
    let result = user.result("query", asked.clone());
    let by_tool = result["structuredContent"].clone();
    // Each door says in its own way whether it is an error (ERR-3).
    let failed = by_api.get("code").is_some();
    assert_eq!(
        result["isError"] == true,
        failed,
        "{asked}: {by_api}, {by_tool}"
    );
    [by_api, by_tool]
}

#[test]
fn tst_2_6_the_doors_give_the_same_values_and_the_same_fingerprint() {
    let Some(replica) = replica_over("parity-values", None, &DOORS) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let mut fingerprints = Vec::new();
    for asked in answered() {
        let answers = at_both_doors(&user, &asked);
        let [by_api, by_tool] = &answers;
        assert_eq!(by_api.get("code"), None, "{asked}: {by_api}");
        assert_eq!(by_tool["inline"], true, "{asked}: {by_tool}");
        assert!(by_api["columns"].is_array(), "{asked}: {by_api}");
        assert_eq!(by_api["columns"], by_tool["columns"], "{asked}");
        assert_eq!(rows(by_api, &asked), rows(by_tool, &asked), "{asked}");
        let [api, tool] = answers.map(|answer| payload(&answer["receipt"])["result"].clone());
        assert!(api["fingerprint"].is_string(), "{asked}: {api}");
        assert_eq!(api, tool, "{asked}");
        fingerprints.push(api["fingerprint"].to_string());
    }
    fingerprints.sort_unstable();
    fingerprints.dedup();
    assert_eq!(fingerprints.len(), answered().len(), "{fingerprints:?}");
}

#[test]
fn tst_2_6_the_doors_give_the_same_rejection() {
    let Some(replica) = replica_over("parity-rejections", None, &DOORS) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    for (asked, code) in refused() {
        let [by_api, by_tool] = at_both_doors(&user, &asked).map(|mut document| {
            let members = document.as_object_mut().unwrap();
            assert!(members.remove("request_id").is_some(), "{asked}");
            document
        });
        let given = by_api["code"].as_str().unwrap_or_default();
        assert!(
            !given.is_empty() && given.starts_with(code),
            "{asked}: {by_api}"
        );
        assert_eq!(by_api, by_tool, "{asked}");
    }
}
