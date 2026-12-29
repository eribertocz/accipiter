//! An element that the model marks unusable, through each door that serves queries, over a real
//! replica (see `isolation_support`): its error has a fixed message, and no name that the question
//! does not have reaches the client or the audit log (REC-6.4a).

#![cfg(test)]

mod common;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::time::Duration;

use common::stored_files;
use isolation_support::Replica;
use isolation_support::exchanges::{Call, send};
use isolation_support::lake::{Fixture, Published, Relation};
use serde_json::{Value, json};

/// The dataset `clients`, which the reader does not see and whose row policy cannot be applied,
/// and `visits`, which reaches it.
const UNUSABLE: Fixture = Fixture {
    name: "unusable",
    relations: &[
        Relation {
            name: "gold.clients",
            columns: &[("client_id", "INTEGER"), ("district", "VARCHAR")],
            published: Published::Pinned,
        },
        Relation {
            name: "gold.visits",
            columns: &[
                ("visit_id", "INTEGER"),
                ("client_ref", "INTEGER"),
                ("reason", "VARCHAR"),
            ],
            published: Published::Pinned,
        },
    ],
    searched: (&["VISITS.REASON"], 100),
    requests: (1_000, 100),
};

/// The message of REC-6.4a.
const MESSAGE: &str = "The model marks a requested element unusable; Menura states the cause in \
    its load warnings when it loads the model";

const SCOPES: [&str; 3] = ["accipiter:discover", "accipiter:query", "accipiter:audit"];

/// What the tool `query` of the MCP door answers to `arguments`.
fn tool(replica: &Replica, token: &str, arguments: &Value) -> Value {
    let body = json!({"id": 1, "jsonrpc": "2.0", "method": "tools/call", "params": {
        "name": "query", "arguments": arguments, "_meta": {
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/protocolVersion": "2026-07-28"}}});
    let body = body.to_string();
    let mut call = Call::new("POST", "/mcp", Some(token)).with_body(&body);
    let others = [
        ("MCP-Protocol-Version", "2026-07-28"),
        ("Mcp-Method", "tools/call"),
        ("Mcp-Name", "query"),
    ];
    call.others = &others;
    send(replica.mcp, &call).json()["result"].clone()
}

/// Checks that `document`, the error of the answer `whole`, is that of an unusable element.
fn assert_fixed(document: &Value, whole: &str) {
    assert_eq!(document["code"], "E0H-01", "{whole}");
    assert_eq!(document["message"], MESSAGE);
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["message"], MESSAGE);
    assert_eq!(diagnostics[0]["location"], document["location"]);
    assert!(document["location"].is_string(), "{whole}");
    assert_no_name(whole);
}

/// Checks that `text` has no name of what makes the element unusable.
fn assert_no_name(text: &str) {
    let text = text.to_lowercase();
    for name in ["clients", "own_district", "district", "distrit"] {
        assert!(!text.contains(name), "{name} is in {text}");
    }
}

// Covers: behavior/request-path.md#33
#[test]
fn rec_6_4a_an_unusable_element_has_a_fixed_message_through_each_door() {
    let settings = lanes_support::settings(&["screen", "agents"], Duration::from_secs(30));
    let Some((replica, _)) = lanes_support::replica_over("unusable", &settings, &UNUSABLE) else {
        return;
    };
    let identity = json!({"subject": "reader-1", "scopes": SCOPES, "roles": ["analyst"],
                          "attributes": {"region": "NORTH"}});
    let api = replica.token("reader-1", &SCOPES, "NORTH");
    let mcp = replica.mcp_token(&identity);
    let post = |path: &str, body: &Value| {
        let body = body.to_string();
        replica.send(&Call::new("POST", path, Some(&api)).with_body(&body))
    };
    for question in [
        json!({"query": {"metrics": ["visit_count"]}}),
        json!({"query": {"dimensions": ["visits.reason"]}}),
        json!({"sql": "SELECT reason FROM unusable.visits"}),
        json!({"sql": "WITH v AS (SELECT reason FROM unusable.visits) SELECT reason FROM v"}),
    ] {
        let mut body = question.clone();
        body["contract"] = json!("accipiter.request");
        body["contract_version"] = json!("1.0.0");
        let explained = post("/v1/explain", &body);
        assert_fixed(&explained.json(), &explained.text());
        for format in ["json", "arrow"] {
            body["result_format"] = json!(format);
            let answer = post("/v1/query", &body);
            assert_fixed(&answer.json(), &answer.text());
        }
        let result = tool(&replica, &mcp, &question);
        assert_eq!(result["isError"], true, "{result}");
        assert_fixed(&result["structuredContent"], &result.to_string());
    }
    let values = post("/v1/values", &json!({"field": "VISITS.REASON"}));
    assert_eq!(values.json()["code"], "ACC_DIS_NOT_FOUND");
    assert_no_name(&values.text());
    let audit = replica.root.join("durable/audit");
    let records = stored_files(&audit);
    let mut told = 0;
    for (_, bytes) in &records {
        let text = String::from_utf8_lossy(bytes);
        assert_no_name(&text);
        told += text.matches("E0H-01").count();
    }
    assert!(told > 0, "the audit log has the code of the error");
}
