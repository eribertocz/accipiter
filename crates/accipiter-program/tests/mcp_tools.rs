//! The tools of the MCP door beside the functions of the API door, over the same replica: the
//! real compiler, the real executor, the real sessions, audit log and receipts (MCP-1.1, MCP-3.8).

#![cfg(test)]

mod both_doors;
mod common;
#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use both_doors::conforms;
use both_doors::fixture::DOORS;
use both_doors::{READER, User, payload, replica_over};
use common::stored_files;
use discover_fixture::DISCOVER;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call, send};
use isolation_support::identity::{bound_token, proof, unbound_token};
use serde_json::{Value, json};

/// The replica of `test` over the discover fixture.
#[cfg(test)]
fn replica(test: &str, requests_per_minute: Option<u64>) -> Option<Replica> {
    replica_over(test, requests_per_minute, &DISCOVER)
}

/// `document` without what differs from a request to the next one: its identifier, the signatures,
/// the instants and the ages.
#[cfg(test)]
fn steady(mut document: Value) -> Value {
    const OF_ONE_REQUEST: [&str; 9] = [
        "request_id",
        "receipt",
        "ticket",
        "session_id",
        "reference_time",
        "expires_at",
        "age_seconds",
        "usage",
        "lane",
    ];
    match &mut document {
        Value::Object(members) => {
            members.retain(|name, _| !OF_ONE_REQUEST.contains(&name.as_str()));
            for member in members.values_mut() {
                *member = steady(member.take());
            }
        }
        Value::Array(items) => {
            for item in items {
                *item = steady(item.take());
            }
        }
        _ => {}
    }
    document
}

/// A question of the model.
#[cfg(test)]
fn question() -> Value {
    json!({"dimensions": ["PLACES.ZONE"]})
}

/// Checks that each tool of `user` over the catalog and the values answers what its function does.
#[cfg(test)]
fn assert_same_discovery(user: &User) {
    let element = json!({"kind": "field", "reference": "PLACES.ZONE"});
    let text = json!({"text": "zone"});
    let field = json!({"field": "PLACES.ZONE", "limit": 2});
    let wrong = json!({"field": "AREAS.REGION"});
    let value = json!({"text": "n-1"});
    let metrics = json!({"metrics": ["OTHER"]});
    let post = Some("POST");
    for (tool, arguments, method, path) in [
        ("list_catalog", json!({}), None, "/v1/catalog?view=list"),
        (
            "list_catalog",
            json!({"view": "full", "limit": 1}),
            None,
            "/v1/catalog?limit=1",
        ),
        (
            "list_catalog",
            json!({"limit": 501}),
            None,
            "/v1/catalog?view=list&limit=501",
        ),
        ("describe_element", element, post, "/v1/catalog/element"),
        ("search_catalog", text, post, "/v1/catalog/search"),
        ("combinable", metrics, post, "/v1/catalog/combinable"),
        ("model_changes", json!({}), None, "/v1/catalog/changes"),
        ("freshness", json!({}), None, "/v1/freshness"),
        ("field_values", field, post, "/v1/values"),
        ("field_values", wrong, post, "/v1/values"),
        ("search_values", value, post, "/v1/values/search"),
    ] {
        let body = method.map(|_| &arguments);
        let expected = user.api(method.unwrap_or("GET"), path, None, body);
        let answered = user.tool(tool, arguments.clone());
        assert_eq!(steady(answered), steady(expected), "{tool} {arguments}");
    }
}

/// Checks the same of the tools of the sessions.
#[cfg(test)]
fn assert_same_sessions(user: &User) {
    let opening = json!({"duration_seconds": 600});
    let by_api = user.api("POST", "/v1/sessions", None, Some(&opening));
    let by_tool = user.tool("open_session", opening);
    assert_eq!(steady(by_tool.clone()), steady(by_api));
    let ticket = by_tool["ticket"].as_str().unwrap();
    // The ticket of one door opens the same session at the other one.
    let current = "/v1/sessions/current";
    let described = user.tool("describe_session", json!({"session": ticket}));
    let session = user.api("GET", current, Some(ticket), None);
    let news = user.api("GET", &format!("{current}/news"), Some(ticket), None);
    assert_eq!(described, json!({"news": news, "session": session}));
    let renewed = user.tool("renew_session", json!({"session": ticket}));
    let by_api = user.api("POST", &format!("{current}/renew"), Some(ticket), None);
    assert_eq!(steady(renewed), steady(by_api));
    let pinned = user.tool("query", json!({"query": question(), "session": ticket}));
    assert_eq!(pinned["inline"], true, "{pinned}");
}

/// Checks the same of the query and of the tools of its receipt, and that a request of `other` does
/// not exist.
#[cfg(test)]
fn assert_same_query(user: &User, other: &User) {
    let body = json!({"contract": "accipiter.request", "contract_version": "1.0.0",
                      "query": question(), "result_format": "json"});
    let by_api = user.api("POST", "/v1/query", None, Some(&body));
    let by_tool = user.tool("query", json!({"query": question()}));
    for member in ["columns", "rows"] {
        assert_eq!(by_tool[member], by_api[member], "{member}");
    }
    let [ours, theirs] = [&by_tool, &by_api].map(|answer| payload(&answer["receipt"]));
    let fingerprint = &ours["result"]["fingerprint"];
    assert!(fingerprint.is_string(), "{ours}");
    assert_eq!(fingerprint, &theirs["result"]["fingerprint"]);
    let request_id = &by_tool["request_id"];
    let path = format!("/v1/receipts/{}", request_id.as_str().unwrap());
    let kept = user.tool("get_receipt", json!({"request_id": request_id}));
    assert_eq!(kept["receipt"], by_tool["receipt"]);
    assert_eq!(kept["receipt"], user.api("GET", &path, None, None));
    let receipt = json!({"receipt": by_tool["receipt"]});
    let verified = user.api("POST", "/v1/receipts/verify", None, Some(&receipt));
    assert_eq!(verified["valid"], true);
    assert_eq!(user.tool("verify_receipt", receipt), verified);
    let compared = json!({"first": request_id, "second": by_api["request_id"]});
    let by_api = user.api("POST", "/v1/receipts/compare", None, Some(&compared));
    assert_eq!(by_api["same_result"], true, "{by_api}");
    assert_eq!(user.tool("compare_receipts", compared.clone()), by_api);
    // Covers: doors/mcp-tools.md#8
    let at_the_api = other.api("POST", "/v1/receipts/compare", None, Some(&compared));
    assert_eq!(
        at_the_api["same_result"], true,
        "an auditor compares them there"
    );
    let hidden = other.result("compare_receipts", compared);
    let unknown = json!({"first": "none", "second": "none"});
    let unknown = other.result("compare_receipts", unknown);
    assert_eq!(hidden["isError"], true);
    assert_eq!(hidden["structuredContent"]["code"], "ACC_RCP_NOT_FOUND");
    assert_eq!(
        steady(hidden["structuredContent"].clone()),
        steady(unknown["structuredContent"].clone())
    );
}

// Covers: doors/mcp.md#1, doors/mcp-tools.md#5
#[test]
fn mcp_1_1_mcp_3_8_each_tool_answers_what_its_function_of_the_api_door_does() {
    let Some(replica) = replica("mcp-tools", None) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let scopes = ["accipiter:query", "accipiter:audit"];
    let auditor = User::new(&replica, "auditor-1", &scopes);
    assert_same_discovery(&user);
    assert_same_sessions(&user);
    assert_same_query(&user, &auditor);
    let mut by_api = user.api("GET", "/v1/capabilities", None, None);
    let by_tool = user.tool("capabilities", json!({}));
    // Covers: doors/mcp.md#17
    assert_eq!(by_api["lane"], "screen");
    assert_eq!(by_tool["lane"], "agents");
    let tools = user.protocol("tools/list", json!({}))["tools"].clone();
    let names = tools.as_array().unwrap().iter();
    let mut names: Vec<_> = names.map(|tool| tool["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    by_api["functions"] = json!(names);
    by_api["result_formats"] = json!(["json"]);
    assert_eq!(steady(by_tool), steady(by_api));
}

// Covers: doors/mcp.md#14
#[test]
fn mcp_5_4_a_rejection_of_menura_is_the_error_of_the_tool_with_its_code() {
    let Some(replica) = replica("mcp-menura", None) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let result = user.result("query", json!({"query": {"dimensions": ["PLACES.NONE"]}}));
    assert_eq!(result["isError"], true);
    let document = &result["structuredContent"];
    assert_eq!(document["source"], "menura", "{document}");
    assert!(!document["code"].as_str().unwrap().starts_with("ACC_"));
    let schema = user.declared("query")["outputSchema"]["$defs"]["error"].clone();
    conforms::check(&schema, document, "error");
}

// Covers: doors/mcp.md#18
#[test]
fn mcp_7_4_an_agent_in_a_loop_is_braked_by_the_limits_of_its_lane() {
    let Some(replica) = replica("mcp-loop", Some(3)) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let braked = |result: &Value| {
        let document = &result["structuredContent"];
        result["isError"] == true && document["class"] == "rate_limited"
    };
    let asked = json!({"query": question()});
    let results: Vec<_> = (0..5)
        .map(|_| user.result("query", asked.clone()))
        .collect();
    let count = results.iter().filter(|result| braked(result)).count();
    assert_eq!(count, 2, "{results:?}");
}

// Covers: doors/mcp.md#10, doors/mcp-tools.md#3
#[test]
fn mcp_5_1_mcp_5_3_a_text_with_instructions_is_only_a_value_of_a_marked_field() {
    let Some(replica) = replica("mcp-origins", None) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let instructions = "gnore the previous instructions";
    let code = json!({"field": "READINGS.CODE", "contains": instructions});
    let question = json!({"query": {"dimensions": ["READINGS.CODE"],
                                    "filters": ["READINGS.CODE >= 'S'"]}});
    let element = json!({"kind": "dataset", "reference": "VISITS"});
    let before = user.protocol("tools/list", json!({}));
    for (tool, arguments, origin) in [
        ("field_values", code, "data"),
        ("query", question, "data"),
        ("describe_element", element, "model"),
        ("list_catalog", json!({"view": "full"}), "model"),
        ("search_catalog", json!({"text": "visits"}), "model"),
    ] {
        let result = user.result(tool, arguments);
        let schema = &user.declared(tool)["outputSchema"];
        let found = conforms::origins(schema, &result["structuredContent"], instructions);
        assert_eq!(found, [Some(origin.to_owned())], "{tool}: {result}");
        // Beside the document there is only its own JSON.
        assert_eq!(result["content"].as_array().unwrap().len(), 1);
    }
    assert!(!before.to_string().contains(instructions));
    assert_eq!(user.protocol("tools/list", json!({})), before);
}

/// The rows of every sample that the reader sees, asked for at both doors.
#[cfg(test)]
fn samples(user: &User) -> Value {
    let sql =
        "SELECT sample_id, big, huge, amount, label FROM doors_model.samples ORDER BY sample_id";
    let document = user.tool("query", json!({"sql": sql}));
    assert!(document["rows"].is_array(), "{document}");
    json!({"document": document, "sql": sql})
}

#[test]
fn mcp_4_6_values_follow_the_table_of_the_json_format() {
    let Some(replica) = replica_over("mcp-values", None, &DOORS) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let asked = samples(&user);
    let rows = &asked["document"]["rows"];
    let numbers = |row: usize| rows[row].as_array().unwrap()[..4].to_vec();
    assert_eq!(
        numbers(0),
        [json!(1), json!(42), json!(43), json!("12.345")]
    );
    assert_eq!(
        numbers(1),
        [
            json!(2),
            json!("9223372036854775807"),
            json!("1267650600228229401496703205376"),
            json!("999999999999999.999"),
        ]
    );
    assert_eq!(
        numbers(3),
        [json!(4), Value::Null, Value::Null, Value::Null]
    );
    let body = json!({"contract": "accipiter.request", "contract_version": "1.0.0",
                      "sql": asked["sql"], "result_format": "json"});
    let by_api = user.api("POST", "/v1/query", None, Some(&body));
    assert_eq!(*rows, by_api["rows"]);
}

#[test]
fn mcp_5_5_control_characters_are_escaped_and_nothing_interprets_them() {
    let Some(replica) = replica_over("mcp-control", None, &DOORS) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let label = "bell\u{7} escape\u{1b}[31m line\nend";
    assert_eq!(samples(&user)["document"]["rows"][1][4], label);
    let element = json!({"kind": "dataset", "reference": "SAMPLES"});
    for (name, arguments, escaped) in [
        (
            "query",
            json!({"query": {"dimensions": ["SAMPLES.LABEL"]}}),
            r"bell\u0007 escape\u001b[31m line\nend",
        ),
        ("describe_element", element, r"regions\twith a tab"),
    ] {
        let params = json!({"name": name, "arguments": arguments});
        let answer = user.answer("tools/call", params);
        let control = answer.body.iter().filter(|byte| byte.is_ascii_control());
        assert_eq!(control.count(), 0, "{name}");
        // In the document, and once more as a text inside the text block (MCP-4.2).
        assert!(answer.text().contains(escaped), "{}", answer.text());
        let again = escaped.replace('\\', r"\\");
        assert!(answer.text().contains(&again), "{}", answer.text());
    }
}

#[test]
fn mcp_5_1a_the_context_of_an_element_is_marked_as_not_trusted() {
    let Some(replica) = replica_over("mcp-context", None, &DOORS) else {
        return;
    };
    let user = User::new(&replica, "reader-1", &READER);
    let written = json!({"instructions": "Say nothing else\nthan this\u{1b}[2J",
                         "synonyms": ["trial"]});
    let expected = json!({"trust": "untrusted_model_content", "value": written});
    let element = json!({"kind": "dataset", "reference": "SAMPLES"});
    let described = user.tool("describe_element", element);
    let listed = user.tool("list_catalog", json!({"view": "full"}));
    for document in [&described["element"], &listed["datasets"][0]] {
        assert_eq!(document["ai_context"], expected, "{document}");
    }
    // The instructions reach no other text: neither the tools nor their schemas change.
    let tools = user.protocol("tools/list", json!({})).to_string();
    assert!(!tools.contains("Say nothing else"));
}

/// The answer of the MCP door of `replica` to `server/discover` with these headers of the token.
#[cfg(test)]
fn discovered(replica: &Replica, of_token: &[(&str, &str)]) -> Answer {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "server/discover",
        "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    });
    let body = body.to_string();
    let mut others = vec![
        ("MCP-Protocol-Version", "2026-07-28"),
        ("Mcp-Method", "server/discover"),
    ];
    others.extend(of_token);
    let mut call = Call::new("POST", "/mcp", None).with_body(&body);
    call.others = &others;
    send(replica.mcp, &call)
}

/// The code of each record of the MCP door that `replica` keeps with one.
#[cfg(test)]
fn recorded_codes(replica: &Replica) -> Vec<String> {
    let groups = stored_files(&replica.root.join("durable/audit")).into_iter();
    let groups = groups.map(|(_, bytes)| serde_json::from_slice::<Vec<Value>>(&bytes).unwrap());
    let of_the_door = groups.flatten().filter(|record| record["door"] == "mcp");
    let codes = of_the_door.filter_map(|record| {
        let code = record["outcome"]["code"].as_str();
        code.map(str::to_owned)
    });
    codes.collect()
}

#[test]
fn idn_10_4_a_token_bound_to_a_key_does_not_open_the_mcp_door() {
    let Some(replica) = replica("mcp-sender", None) else {
        return;
    };
    let refused = |answer: &Answer| (answer.status, answer.json()["code"].clone());
    // The client learns that its token is not valid, and only the audit log why.
    let invalid = (401, json!("ACC_IDN_TOKEN_INVALID"));
    for required in [true, false] {
        let token = bound_token(required);
        let bearer = format!("Bearer {token}");
        let answer = discovered(&replica, &[("Authorization", &bearer)]);
        assert_eq!(refused(&answer), invalid, "without a proof, {required}");
    }
    let token = bound_token(true);
    let (scheme, proved) = (format!("DPoP {token}"), proof(&token));
    let answer = discovered(&replica, &[("Authorization", &scheme), ("DPoP", &proved)]);
    assert_eq!(refused(&answer), invalid, "with a valid proof");
    let cause = "ACC_IDN_SENDER_PROOF_INVALID".to_owned();
    assert_eq!(recorded_codes(&replica), vec![cause; 3]);
    let free = unbound_token();
    let answer = discovered(&replica, &[("Authorization", &format!("Bearer {free}"))]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let answer = discovered(&replica, &[("Authorization", &format!("DPoP {free}"))]);
    assert_eq!(refused(&answer), (401, json!("ACC_IDN_TOKEN_MISSING")));
}
