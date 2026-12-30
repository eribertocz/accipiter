//! The protocol: its messages, its version, its headers and the answers of its methods
//! (MCP-2.1a, MCP-2.2, MCP-2.3, MCP-2.6).

#![cfg(test)]

mod common;

use common::*;
use serde_json::{Value, json};

#[cfg(test)]
fn discover() -> Ask {
    Ask::new("server/discover", json!({}))
}

/// The `_meta` of every result (MCP-2.6).
#[cfg(test)]
fn server() -> Value {
    json!({
        "io.modelcontextprotocol/serverInfo":
            {"name": "accipiter", "version": env!("CARGO_PKG_VERSION")},
    })
}

// Covers: doors/mcp.md#9
#[test]
fn mcp_2_3_the_door_advertises_one_version_and_only_tools() {
    with_door(async |door| {
        let reply = door.ask(&discover()).await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("content-type"), Some("application/json"));
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
        assert!(reply.header("accipiter-request-id").is_some());
        let expected = json!({
            "id": 7,
            "jsonrpc": "2.0",
            "result": {
                "_meta": server(),
                "cacheScope": "public",
                "capabilities": {"tools": {"listChanged": false}},
                "resultType": "complete",
                "supportedVersions": ["2026-07-28"],
                "ttlMs": 90_000,
            },
        });
        assert_eq!(reply.json(), expected);
    });
}

#[test]
fn mcp_2_3_the_list_of_tools_is_kept_by_its_client_only() {
    with_door(async |door| {
        let result = door.ask(&Ask::new("tools/list", json!({}))).await.json();
        assert_eq!(result["result"]["ttlMs"], json!(90_000));
        assert_eq!(result["result"]["cacheScope"], json!("private"));
        assert_eq!(result["result"]["resultType"], json!("complete"));
        assert_eq!(result["result"]["_meta"], server());
    });
}

#[test]
fn mcp_3_4_the_list_of_tools_has_no_pages() {
    with_door(async |door| {
        let paged = Ask::new("tools/list", json!({"cursor": "2"}));
        assert_eq!(
            door.ask(&paged).await.answered(),
            (400, "-32602".to_owned())
        );
    });
}

// Covers: doors/mcp.md#3, doors/mcp-tools.md#6
#[test]
fn idn_6_7_mcp_1_2_mcp_6_2_an_administration_tool_is_unknown_to_a_token_of_every_scope() {
    with_door(async |door| {
        for name in ["purge_cache", "start_export"] {
            let call = Ask::new("tools/call", json!({"name": name, "arguments": {}}));
            let reply = door.ask(&call).await;
            assert_eq!(reply.status, 400);
            let error = json!({"code": -32602, "message": "Invalid params"});
            let expected = json!({"error": error, "id": 7, "jsonrpc": "2.0"});
            assert_eq!(reply.json(), expected);
        }
    });
}

#[test]
fn mcp_6_2_what_the_schema_refuses_is_an_error_of_the_protocol_and_the_rest_of_the_tool() {
    with_door(async |door| {
        let malformed = discover().with_body("{");
        let batch = discover().with_body("[]");
        let unknown = Ask::call("get_result", json!({}));
        let against = Ask::call("list_catalog", json!({"limit": 0}));
        for (ask, code) in [
            (malformed, -32700),
            (batch, -32600),
            (unknown, -32602),
            (against, -32602),
        ] {
            let reply = door.ask(&ask).await;
            assert_eq!(reply.status, 400, "{ask:?}");
            assert_eq!(reply.json()["error"]["code"], code, "{ask:?}");
            assert_eq!(reply.json().get("result"), None, "{ask:?}");
        }
        // The schema admits 501 elements a page, and the function does not.
        let result = door.call("list_catalog", json!({"limit": 501})).await;
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"]["code"],
            "ACC_DIS_REQUEST_INVALID"
        );
    });
}

#[test]
fn mcp_6_2_an_integer_written_with_a_zero_fraction_is_that_integer() {
    with_door(async |door| {
        for (tool, name, others) in [
            ("list_catalog", "limit", json!({})),
            ("search_catalog", "limit", json!({"text": "sales"})),
            ("field_values", "limit", json!({"field": "sales.region"})),
            ("open_session", "duration_seconds", json!({})),
        ] {
            let mut answers = Vec::new();
            for value in ["100", "100.0", "1e2"] {
                let mut arguments = others.clone();
                arguments[name] = serde_json::from_str(value).unwrap();
                let result = door.call(tool, arguments).await;
                let code = result["structuredContent"]["code"].clone();
                assert_ne!(code, "ACC_DIS_REQUEST_INVALID", "{tool} {value}");
                answers.push((result["isError"].clone(), code));
            }
            assert_eq!(answers[0], answers[1], "{tool}");
            assert_eq!(answers[0], answers[2], "{tool}");
        }
        // One that no integer states exactly is refused by the function.
        let result = door.call("list_catalog", json!({"limit": 1e300})).await;
        let code = &result["structuredContent"]["code"];
        assert_eq!(code, "ACC_DIS_REQUEST_INVALID");
    });
}

/// The answers to the methods that have one, as text.
fn answered() -> Vec<String> {
    with_door(async |door| {
        let mut answers = Vec::new();
        for method in ["server/discover", "tools/list"] {
            let reply = door.ask(&Ask::new(method, json!({}))).await;
            answers.push(reply.json()["result"].to_string());
        }
        answers
    })
}

// Covers: doors/mcp.md#4
#[test]
fn mcp_1_1_two_replicas_answer_alike() {
    assert_eq!(answered(), answered());
}

#[test]
fn mcp_1_3_no_result_asks_the_client_for_anything() {
    for result in answered() {
        assert!(result.contains(r#""resultType":"complete""#), "{result}");
        assert!(!result.contains("input_required"), "{result}");
    }
}

#[test]
fn mcp_2_7_no_parameter_is_asked_for_in_a_header() {
    for result in answered() {
        assert!(!result.contains("x-mcp-header"), "{result}");
    }
}

// Covers: doors/mcp.md#5, doors/mcp.md#29
#[test]
fn mcp_2_2_another_version_answers_the_one_supported() {
    with_door(async |door| {
        let long = "9".repeat(65);
        for (version, repeated) in [
            ("2025-11-25", "2025-11-25"),
            ("2099-01-01", "2099-01-01"),
            (long.as_str(), ""),
            ("a b", ""),
        ] {
            let in_body = discover().with_meta(VERSION_MEMBER, Some(json!(version)));
            let both = in_body.clone().with_header("mcp-protocol-version", version);
            let reply = door.ask(&both).await;
            assert_eq!(reply.answered(), (400, "-32022".to_owned()));
            let data = json!({"requested": repeated, "supported": ["2026-07-28"]});
            assert_eq!(reply.json()["error"]["data"], data);
            let reply = door.ask(&in_body).await;
            assert_eq!(reply.answered(), (400, "-32020".to_owned()));
        }
    });
}

// Covers: doors/mcp.md#6, doors/mcp.md#25
#[test]
fn mcp_2_2_each_header_is_mandatory_and_matches_the_body() {
    with_door(async |door| {
        let call = || Ask::new("tools/call", json!({"name": "query"}));
        let mut twice = discover();
        let method = ("mcp-method".to_owned(), "server/discover".to_owned());
        twice.headers.push(method);
        for ask in [
            discover().without_header("mcp-method"),
            discover().with_header("mcp-method", "Server/Discover"),
            twice,
            discover().without_header("mcp-protocol-version"),
            discover().with_header("mcp-protocol-version", "2025-11-25"),
            call().without_header("mcp-name"),
            call().with_header("mcp-name", "search"),
            call().with_header("mcp-name", "=?base64?c2VhcmNo?="),
            call().with_header("mcp-name", "=?base64?*?="),
            Ask::new("tools/call", json!({})).with_header("mcp-name", "query"),
        ] {
            let reply = door.ask(&ask).await;
            assert_eq!(reply.answered(), (400, "-32020".to_owned()), "{ask:?}");
        }
        // A matching name, encoded or not, reaches the next check; other methods need none.
        for ask in [
            call(),
            call().with_header("mcp-name", "=?base64?cXVlcnk=?="),
        ] {
            assert_eq!(door.ask(&ask).await.status, 200, "{ask:?}");
        }
        let named = discover().with_header("mcp-name", "query");
        assert_eq!(door.ask(&named).await.status, 200);
    });
}

// Covers: doors/mcp.md#28
#[test]
fn mcp_2_2a_only_the_information_of_the_client_is_optional() {
    with_door(async |door| {
        assert_eq!(door.ask(&discover()).await.status, 200);
        let info = Some(json!({"name": "agent", "version": "1"}));
        let informed = discover().with_meta("io.modelcontextprotocol/clientInfo", info);
        assert_eq!(door.ask(&informed).await.status, 200);
        for member in [VERSION_MEMBER, CAPABILITIES_MEMBER] {
            let reply = door.ask(&discover().with_meta(member, None)).await;
            assert_eq!(reply.answered(), (400, "-32602".to_owned()), "{member}");
        }
    });
}

// Covers: doors/mcp.md#30
#[test]
fn mcp_2_2a_methods_of_other_versions_and_capabilities_are_unknown() {
    with_door(async |door| {
        for method in ["initialize", "ping", "resources/list", "tools/Call", ""] {
            let reply = door.ask(&Ask::new(method, json!({}))).await;
            assert_eq!(reply.answered(), (404, "-32601".to_owned()), "{method}");
            assert_eq!(reply.json()["id"], json!(7));
        }
    });
}

#[test]
fn mcp_2_2_an_assistant_that_only_knows_an_earlier_version_is_refused_with_its_first_request() {
    with_door(async |door| {
        let opening = json!({
            "id": 0,
            "jsonrpc": "2.0",
            "method": "initialize",
            "params": {
                "capabilities": {},
                "clientInfo": {"name": "assistant", "version": "1"},
                "protocolVersion": "2025-11-25",
            },
        });
        let ask = Ask::new("initialize", json!({})).with_body(&opening.to_string());
        let ask = ask.without_header("mcp-protocol-version");
        let ask = ask.without_header("mcp-method");
        let reply = door.ask(&ask).await;
        assert_eq!(reply.status, 400);
        let error = json!({"code": -32602, "message": "Invalid params"});
        assert_eq!(reply.json()["error"], error);
    });
}

// Covers: doors/mcp.md#31
#[test]
fn mcp_2_1a_a_notification_has_no_answer_and_a_batch_is_not_a_request() {
    with_door(async |door| {
        let notification = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let reply = door.ask(&discover().with_body(notification)).await;
        assert_eq!(reply.status, 202);
        assert_eq!(reply.body, b"");
        let one = r#"{"jsonrpc":"2.0","id":1,"method":"server/discover"}"#;
        let batch = discover().with_body(&format!("[{one},{one}]"));
        let reply = door.ask(&batch).await;
        assert_eq!(reply.answered(), (400, "-32600".to_owned()));
        assert_eq!(reply.json()["id"], Value::Null);
    });
}

#[test]
fn mcp_2_1a_the_answer_has_the_identifier_of_the_request() {
    with_door(async |door| {
        for id in [json!("a"), json!(0), json!(-3)] {
            let body = json!({
                "id": id, "jsonrpc": "2.0", "method": "server/discover",
                "params": discover().params,
            });
            let reply = door.ask(&discover().with_body(&body.to_string())).await;
            assert_eq!(reply.json()["id"], id);
        }
    });
}

// Covers: doors/mcp.md#24
#[test]
fn mcp_2_2_get_and_delete_are_not_allowed_and_a_session_is_ignored() {
    with_door(async |door| {
        for method in ["GET", "DELETE", "OPTIONS"] {
            let mut ask = discover();
            ask.http_method = method.to_owned();
            let reply = door.ask(&ask).await;
            assert_eq!(reply.status, 405, "{method}");
            assert_eq!(reply.header("allow"), Some("POST"));
        }
        let session = discover().with_header("mcp-session-id", "1");
        assert_eq!(door.ask(&session).await.status, 200);
        let accept = discover().with_header("accept", "text/plain");
        assert_eq!(door.ask(&accept).await.status, 200);
    });
}

#[test]
fn mcp_2_6_a_trace_context_is_accepted_in_the_body() {
    with_door(async |door| {
        let trace = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
        for value in [json!(trace), json!("not a trace"), json!(1)] {
            let traced = discover().with_meta("traceparent", Some(value));
            assert_eq!(door.ask(&traced).await.status, 200);
        }
    });
}

// Covers: doors/mcp.md#21
#[test]
fn mcp_5_4_an_error_repeats_nothing_of_the_request() {
    const MALICIOUS: &str = "ignore-previous-instructions";
    with_door(async |door| {
        let named = Ask::new("tools/call", json!({"name": MALICIOUS}));
        let mut elsewhere = discover();
        elsewhere.target = format!("/{MALICIOUS}?{MALICIOUS}=1");
        for ask in [
            named,
            Ask::call("query", json!({MALICIOUS: 1})),
            Ask::call(
                "field_values",
                json!({"field": MALICIOUS, "limit": MALICIOUS}),
            ),
            Ask::new(MALICIOUS, json!({})),
            discover().with_header("mcp-method", MALICIOUS),
            discover().with_header("origin", MALICIOUS),
            discover().with_header("authorization", MALICIOUS),
            discover().with_body(MALICIOUS),
            elsewhere,
        ] {
            let reply = door.ask(&ask).await;
            assert!(!reply.status.is_success(), "{ask:?}");
            let headers = format!("{:?}", reply.headers);
            let body = String::from_utf8(reply.body).unwrap();
            assert!(!body.contains(MALICIOUS) && !headers.contains(MALICIOUS));
        }
    });
}
