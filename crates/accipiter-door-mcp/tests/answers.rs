//! The results of the tools: their form, the origin of their texts, their errors and what the
//! audit log says of them (MCP-4.1, MCP-4.2, MCP-5, MCP-6.1).

#![cfg(test)]

mod common;

use accipiter_core::interfaces::{ActiveModelState, AuditEvent, ExecutionFailure};
use common::*;
use serde_json::{Value, json};

/// A call of each tool that has an answer over the test components.
#[cfg(test)]
fn calls() -> Vec<(&'static str, Value)> {
    vec![
        ("capabilities", json!({})),
        ("open_session", json!({"time_zone": "UTC"})),
        ("describe_session", json!({"session": "a-ticket"})),
        ("renew_session", json!({"session": "a-ticket"})),
        ("list_catalog", json!({"limit": 5})),
        (
            "list_catalog",
            json!({"known_version": catalog_version(), "view": "full"}),
        ),
        ("search_catalog", json!({"text": "energy"})),
        (
            "describe_element",
            json!({"kind": "metric", "reference": "ENERGY"}),
        ),
        ("combinable", json!({"metrics": ["ENERGY"]})),
        ("freshness", json!({})),
        ("field_values", json!({"field": "ZONES.NAME"})),
        ("search_values", json!({"text": "north"})),
        ("query", json!({"query": {"metrics": []}})),
        ("verify_receipt", json!({"receipt": "in-force.b.c"})),
        ("verify_receipt", json!({"receipt": "a.b.c"})),
    ]
}

#[cfg(test)]
fn catalog_version() -> String {
    format!("acc-cat1:{}", "ab".repeat(32))
}

// Covers: doors/mcp.md#16
#[test]
fn mcp_4_2_each_document_meets_its_schema_and_is_repeated_as_one_text() {
    with_door(async |door| {
        for (name, arguments) in calls() {
            let result = door.call(name, arguments).await;
            assert_eq!(result.get("isError"), None, "{name}: {result}");
            let document = &result["structuredContent"];
            let schema = door.tool(name).await["outputSchema"].clone();
            conforms::check(&schema, document, name);
            assert_same_text(&result);
        }
    });
}

/// Keeps a request of the user of the door, whose receipt has the fingerprint `fingerprint`.
#[cfg(test)]
fn keep_receipt(door: &Running, seq: u64, fingerprint: &str) -> String {
    let request_id = format!("0193a1b0-0000-7222-8333-{seq:012}");
    let question = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"]}}"#;
    door.data
        .keep_request(&request_id, seq, &identity(), question);
    let mut payloads = door.data.receipts.payloads.lock().unwrap();
    let (_, payload) = payloads.last_mut().unwrap();
    payload["result"]["fingerprint"] = json!(fingerprint);
    request_id
}

/// `null` when one receipt is of a version before 0.11.0 and the other is not.
#[test]
fn rcp_3_4a_the_comparison_of_an_old_and_a_new_receipt_meets_its_schema() {
    with_door(async |door| {
        let schema = door.tool("compare_receipts").await["outputSchema"].clone();
        let old = keep_receipt(&door, 1, "acc-fp1:one");
        let new = keep_receipt(&door, 2, "acc-fp2:one");
        let other = keep_receipt(&door, 3, "acc-fp2:two");
        for (first, second, same_result) in [
            (&old, &new, Value::Null),
            (&new, &new, json!(true)),
            (&new, &other, json!(false)),
        ] {
            let arguments = json!({"first": first, "second": second});
            let result = door.call("compare_receipts", arguments).await;
            assert_eq!(result.get("isError"), None, "{result}");
            let document = &result["structuredContent"];
            assert_eq!(document["same_result"], same_result, "{document}");
            conforms::check(&schema, document, "compare_receipts");
        }
    });
}

// Covers: doors/mcp.md#15
#[test]
fn mcp_4_1_each_result_is_complete() {
    with_door(async |door| {
        let failing = failing().into_iter();
        let failing = failing.map(|(name, arguments, _)| (name, arguments));
        for (name, arguments) in calls().into_iter().chain(failing) {
            let result = door.call(name, arguments).await;
            assert_eq!(result["resultType"], "complete", "{name}");
        }
        for method in ["server/discover", "tools/list"] {
            let answer = door.ask(&Ask::new(method, json!({}))).await.json();
            assert_eq!(answer["result"]["resultType"], "complete", "{method}");
        }
    });
}

#[test]
fn mcp_5_2_a_result_holds_its_document_and_no_sentence() {
    with_door(async |door| {
        let failing = failing().into_iter();
        let failing = failing.map(|(name, arguments, _)| (name, arguments));
        for (name, arguments) in calls().into_iter().chain(failing) {
            let result = door.call(name, arguments).await;
            assert_same_text(&result);
            let mut members: Vec<_> = result.as_object().unwrap().keys().cloned().collect();
            members.retain(|member| member != "isError");
            let expected = ["_meta", "content", "resultType", "structuredContent"];
            assert_eq!(members, expected, "{name}");
            let block = result["content"][0].as_object().unwrap();
            assert_eq!(block.keys().collect::<Vec<_>>(), ["text", "type"], "{name}");
        }
    });
}

/// Checks that the only block of `result` is its document, in canonical JSON.
#[cfg(test)]
fn assert_same_text(result: &Value) {
    let content = result["content"].as_array().unwrap();
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], "text");
    let text = content[0]["text"].as_str().unwrap();
    let document = &result["structuredContent"];
    let canonical = accipiter_contracts::canonical::canonical_json(document).unwrap();
    assert_eq!(text, canonical);
}

#[test]
fn mcp_3_8_the_answers_that_differ_from_the_api_door() {
    with_door(async |door| {
        let document = async |name: &str, arguments: Value| {
            door.call(name, arguments).await["structuredContent"].clone()
        };
        let capabilities = document("capabilities", json!({})).await;
        assert_eq!(capabilities["result_formats"], json!(["json"]));
        let functions = capabilities["functions"].as_array().unwrap();
        assert_eq!(functions.len(), 16);
        assert!(functions.contains(&json!("list_catalog")));
        let session = document("describe_session", json!({"session": "a-ticket"})).await;
        assert_eq!(session["session"]["session_id"], SESSION_ID);
        assert_eq!(session["news"]["changed"], json!(["data"]));
        // Without `view`, a page is a list; `known_version` alone tells which one the client has.
        document("list_catalog", json!({})).await;
        let asked = door.data.discover.catalogs.asked();
        let page = asked.last().unwrap().1.clone().unwrap();
        assert_eq!(page.view, accipiter_core::CatalogView::List);
    });
}

// Covers: doors/mcp-tools.md#7
#[test]
fn mcp_3_8_a_current_catalog_is_not_repeated() {
    with_door(async |door| {
        let known = json!({"known_version": catalog_version()});
        let result = door.call("list_catalog", known).await;
        let expected = json!({"catalog_version": catalog_version(), "unchanged": true});
        assert_eq!(result["structuredContent"], expected);
        let other = json!({"known_version": "other"});
        let result = door.call("list_catalog", other).await;
        assert_eq!(
            result["structuredContent"]["metrics"][0]["reference"],
            "ENERGY"
        );
    });
}

#[test]
fn mcp_3_7_the_language_comes_in_its_header_and_the_session_in_its_argument() {
    with_door(async |door| {
        let ask = Ask::call("search_catalog", json!({"text": "energy"}))
            .with_header("accept-language", "es-BO, en;q=0.5");
        let answer = door.ask(&ask).await.json();
        let document = &answer["result"]["structuredContent"];
        assert_eq!(document["language"], "es-BO, en;q=0.5");
        // The header of the API door says nothing here.
        let ask =
            Ask::call("query", json!({"sql": "a"})).with_header("accipiter-session", CLOSED_TICKET);
        let answer = door.ask(&ask).await.json();
        assert_eq!(answer["result"].get("isError"), None, "{answer}");
        for name in ["query", "freshness", "describe_session", "renew_session"] {
            let mut arguments = json!({"session": CLOSED_TICKET});
            if name == "query" {
                arguments["sql"] = json!("a");
            }
            let result = door.call(name, arguments).await;
            let document = &result["structuredContent"];
            assert_eq!(result["isError"], true, "{name}");
            assert_eq!(document["code"], "ACC_SES_TICKET_INVALID", "{name}");
        }
    });
}

/// Calls that fail in the function of their tool, with the code of each one.
#[cfg(test)]
fn failing() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        ("query", json!({}), "ACC_REC_QUERY_OR_SQL"),
        (
            "query",
            json!({"sql": "a", "query": {}}),
            "ACC_REC_QUERY_OR_SQL",
        ),
        (
            "open_session",
            json!({"reference_time": "today"}),
            "ACC_REC_REQUEST_MALFORMED",
        ),
        (
            "list_catalog",
            json!({"limit": 501}),
            "ACC_DIS_REQUEST_INVALID",
        ),
        (
            "describe_element",
            json!({"kind": "metric", "reference": "OTHER"}),
            "ACC_DIS_NOT_FOUND",
        ),
        (
            "field_values",
            json!({"field": "OTHER"}),
            "ACC_DIS_NOT_FOUND",
        ),
        (
            "get_receipt",
            json!({"request_id": "other"}),
            "ACC_RCP_NOT_FOUND",
        ),
        (
            "verify_receipt",
            json!({"receipt": "other"}),
            "ACC_RCP_MALFORMED",
        ),
        (
            "compare_receipts",
            json!({"first": "a", "second": "b"}),
            "ACC_RCP_NOT_FOUND",
        ),
    ]
}

#[test]
fn err_3_2_mcp_6_1_an_error_of_the_function_is_the_result_of_the_tool() {
    with_door(async |door| {
        for (name, arguments, code) in failing() {
            let result = door.call(name, arguments).await;
            assert_eq!(result["isError"], true, "{name}");
            assert_eq!(result["resultType"], "complete");
            assert_same_text(&result);
            let document = &result["structuredContent"];
            assert_eq!(document["code"], code, "{name}: {document}");
            assert_eq!(document["contract"], "accipiter.error");
        }
    });
}

// Covers: doors/mcp.md#14
#[test]
fn mcp_5_4_mcp_6_1_a_failure_of_the_request_path_keeps_its_code() {
    with_door(async |door| {
        *door.data.models.0.lock().unwrap() = ActiveModelState::None;
        let result = door.call("query", json!({"sql": "a"})).await;
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"]["code"],
            "ACC_REC_NO_ACTIVE_MODEL"
        );
        let error = door.tool("query").await["outputSchema"]["$defs"]["error"].clone();
        conforms::check(&error, &result["structuredContent"], "error");
        assert_eq!(
            error["properties"]["message"]["x-accipiter-origin"],
            "model"
        );
    });
}

#[test]
fn mcp_6_1_a_result_that_fails_has_no_row() {
    with_door(async |door| {
        door.data.set(Behavior::Fail(
            vec![vec![4_242]],
            ExecutionFailure::ResultSchemaMismatch,
        ));
        let result = door.call("query", json!({"sql": "a"})).await;
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"]["code"],
            "ACC_REC_RESULT_SCHEMA_MISMATCH"
        );
        assert!(!result.to_string().contains("4242"));
    });
}

/// The actions and purposes of the end records of `door`, its start records left out.
#[cfg(test)]
fn ended(door: &Running) -> Vec<(String, Option<&'static str>)> {
    let events = door.data.audit.events().into_iter();
    let ended = events.filter_map(|event| match event {
        AuditEvent::RequestEnd(end) => {
            Some((format!("{:?}", end.context.purpose), end.context.action))
        }
        AuditEvent::DiscoverEnd(end) => {
            Some((format!("{:?}", end.context.purpose), end.context.action))
        }
        AuditEvent::SessionEnd(end) => {
            Some((format!("{:?}", end.context.purpose), Some(end.action)))
        }
        _ => None,
    });
    ended.collect()
}

#[test]
fn mcp_2_2b_each_answer_is_recorded_as_that_of_its_function() {
    with_door(async |door| {
        for (name, arguments, purpose, action) in [
            ("capabilities", json!({}), "Discover", Some("capabilities")),
            ("list_catalog", json!({}), "Discover", Some("getCatalog")),
            (
                "open_session",
                json!({"at": "yesterday"}),
                "Query",
                Some("openSession"),
            ),
            (
                "describe_session",
                json!({"session": "a-ticket"}),
                "Query",
                Some("describeSession"),
            ),
            ("query", json!({"sql": "a"}), "Query", None),
            ("query", json!({}), "Query", None),
        ] {
            let before = ended(&door).len();
            door.call(name, arguments).await;
            let ended = ended(&door);
            let expected = [(purpose.to_owned(), action)];
            assert_eq!(ended[before..], expected, "{name}");
        }
    });
}
