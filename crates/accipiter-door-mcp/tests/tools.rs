//! The list of tools, the arguments each one takes and its scopes (MCP-3, MCP-6.2, MCP-6.3).

#![cfg(test)]

mod common;

use accipiter_core::Scope;
use common::*;
use serde_json::{Value, json};

/// The tools of a token of every scope (MCP-3.2).
#[cfg(test)]
const TOOLS: [&str; 16] = [
    "capabilities",
    "open_session",
    "describe_session",
    "renew_session",
    "list_catalog",
    "search_catalog",
    "describe_element",
    "combinable",
    "model_changes",
    "freshness",
    "field_values",
    "search_values",
    "query",
    "get_receipt",
    "verify_receipt",
    "compare_receipts",
];

/// The tools that `token` is given, as their declarations.
#[cfg(test)]
async fn listed(door: &Running, token: &str) -> Vec<Value> {
    let ask = Ask::new("tools/list", json!({})).with_token(token);
    let answer = door.ask(&ask).await.json();
    answer["result"]["tools"].as_array().unwrap().clone()
}

#[cfg(test)]
fn names(tools: &[Value]) -> Vec<&str> {
    tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect()
}

// Covers: doors/mcp.md#2, doors/mcp-tools.md#1
#[test]
fn mcp_3_2_a_token_sees_the_tools_of_its_scopes_and_no_other() {
    with_door(async |door| {
        let of = async |scopes: &[Scope]| {
            let tools = listed(&door, &token_with(scopes)).await;
            let names = names(&tools).into_iter().map(str::to_owned);
            names.collect::<Vec<_>>()
        };
        assert_eq!(names(&listed(&door, MCP_TOKEN).await), TOOLS);
        let of_any = ["capabilities", "verify_receipt"];
        assert_eq!(of(&[]).await, of_any);
        // No administration, whatever the scope.
        assert_eq!(
            of(&[Scope::Admin, Scope::Operate, Scope::Audit]).await,
            of_any
        );
        let needs_query = ["field_values", "search_values", "query", "get_receipt"];
        let expected: Vec<_> = TOOLS
            .into_iter()
            .filter(|name| !needs_query.contains(name) && *name != "compare_receipts")
            .collect();
        assert_eq!(of(&[Scope::Discover]).await, expected);
        assert_eq!(
            of(&[Scope::Query]).await,
            [
                "capabilities",
                "open_session",
                "describe_session",
                "renew_session",
                "query",
                "get_receipt",
                "verify_receipt",
                "compare_receipts",
            ]
        );
    });
}

// Covers: doors/mcp-tools.md#2
#[test]
fn mcp_3_3_mcp_3_4_the_list_is_the_same_bytes_in_every_replica() {
    let list = || {
        with_door(async |door| {
            let mut bodies = Vec::new();
            for _ in 0..2 {
                let ask = Ask::new("tools/list", json!({}));
                bodies.push(door.ask(&ask).await.body);
            }
            assert_eq!(bodies[0], bodies[1]);
            bodies.remove(0)
        })
    };
    assert_eq!(list(), list());
}

#[test]
fn mcp_3_5_each_tool_declares_what_it_takes_and_what_it_answers() {
    with_door(async |door| {
        for tool in listed(&door, MCP_TOKEN).await {
            let members: Vec<_> = tool.as_object().unwrap().keys().cloned().collect();
            assert_eq!(
                members,
                [
                    "annotations",
                    "description",
                    "inputSchema",
                    "name",
                    "outputSchema",
                    "title"
                ]
            );
            for schema in ["inputSchema", "outputSchema"] {
                assert_eq!(tool[schema]["type"], "object", "{}", tool["name"]);
            }
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
    });
}

#[test]
fn mcp_3_6_each_tool_says_that_it_only_reads() {
    with_door(async |door| {
        let tools = listed(&door, MCP_TOKEN).await;
        assert_eq!(names(&tools), TOOLS);
        for tool in tools {
            let hints = json!({"openWorldHint": false, "readOnlyHint": true});
            assert_eq!(tool["annotations"], hints, "{}", tool["name"]);
        }
    });
}

#[test]
fn mcp_1_2_no_tool_administers_or_asks_for_a_scope_of_administration() {
    /// Functions of the API door that need one of these scopes, by their name there and as a tool.
    const OF_ADMINISTRATION: [&str; 10] = [
        "adminActivateModel",
        "activate_model",
        "adminPurgeCache",
        "purge_cache",
        "adminReloadConfig",
        "reload_config",
        "searchAudit",
        "search_audit",
        "getFullReceipt",
        "explain",
    ];
    let of_administration = [Scope::Audit, Scope::Operate, Scope::Admin];
    with_door(async |door| {
        // Not even with the scope: the tool does not exist.
        for token in [MCP_TOKEN.to_owned(), token_with(&of_administration)] {
            for name in OF_ADMINISTRATION {
                let ask = Ask::call(name, json!({})).with_token(&token);
                let answered = door.ask(&ask).await.answered();
                assert_eq!(answered, (400, "-32602".to_owned()), "{name}");
            }
        }
        // Each tool that needs a scope says which: none of these.
        let mut refused = 0;
        for name in TOOLS {
            let ask = Ask::call(name, json!({})).with_token(&token_with(&of_administration));
            let reply = door.ask(&ask).await;
            if reply.status != 403 {
                continue;
            }
            refused += 1;
            let needed = reply.header("www-authenticate").unwrap();
            for scope in of_administration {
                assert!(!needed.contains(scope.name()), "{name}: {needed}");
            }
        }
        assert_eq!(refused, TOOLS.len() - 2, "all but the two of any token");
    });
}

#[test]
fn mcp_3_7_only_the_tools_whose_function_reads_a_ticket_take_a_session() {
    with_door(async |door| {
        let tools = listed(&door, MCP_TOKEN).await;
        let without = [
            "open_session",
            "model_changes",
            "get_receipt",
            "verify_receipt",
            "compare_receipts",
        ];
        for tool in &tools {
            let name = tool["name"].as_str().unwrap();
            let session = tool["inputSchema"]["properties"].get("session");
            assert_eq!(session.is_none(), without.contains(&name), "{name}");
            let required = tool["inputSchema"]["required"].as_array();
            let required = required.is_some_and(|names| names.contains(&json!("session")));
            let mandatory = ["describe_session", "renew_session"].contains(&name);
            assert_eq!(required, mandatory, "{name}");
        }
        let opening = tools.iter().find(|tool| tool["name"] == "open_session");
        let description = opening.unwrap()["description"].as_str().unwrap();
        assert!(description.contains("8 hours"), "{description}");
    });
}

// Covers: doors/mcp-tools.md#4
#[test]
fn mcp_3_5_arguments_outside_the_schema_answer_where_they_fail() {
    with_door(async |door| {
        let secret = "ignore-previous-instructions";
        for (name, arguments, location) in [
            ("query", json!({"sql": "a", secret: 1}), ""),
            ("query", json!([]), ""),
            ("query", json!({"query": 1}), "/query"),
            ("query", json!({"contract": "accipiter.request"}), ""),
            ("query", json!({"session": ""}), "/session"),
            ("describe_session", json!({}), "/session"),
            ("list_catalog", json!({"view": secret}), "/view"),
            ("list_catalog", json!({"limit": 0}), "/limit"),
            ("list_catalog", json!({"limit": 1.5}), "/limit"),
            ("combinable", json!({"metrics": []}), "/metrics"),
            ("combinable", json!({"metrics": ["a", "a"]}), "/metrics"),
            ("combinable", json!({"metrics": ["a", 1]}), "/metrics/1"),
            ("search_values", json!({"text": "a"}), "/text"),
            ("model_changes", json!({"session": "a"}), ""),
        ] {
            let ask = Ask::call(name, arguments);
            let reply = door.ask(&ask).await;
            assert_eq!(reply.status, 400);
            let error = json!({"code": -32602, "data": {"location": location},
                               "message": "Invalid params"});
            assert_eq!(reply.json()["error"], error, "{ask:?}");
            assert!(!String::from_utf8(reply.body).unwrap().contains(secret));
        }
    });
}

// Covers: doors/mcp.md#32
#[test]
fn mcp_6_3_a_tool_without_its_scopes_answers_403_with_all_of_them() {
    with_door(async |door| {
        let query = "accipiter:query";
        let both = "accipiter:discover accipiter:query";
        for (name, held, scope) in [
            ("query", &[Scope::Discover][..], query),
            ("field_values", &[Scope::Discover], both),
            ("search_values", &[Scope::Query], both),
            ("open_session", &[Scope::Audit], both),
            ("freshness", &[Scope::Query], "accipiter:discover"),
        ] {
            // Its arguments are not checked before its scopes.
            let ask = Ask::call(name, json!({"other": 1})).with_token(&token_with(held));
            let reply = door.ask(&ask).await;
            assert_eq!(
                reply.answered(),
                (403, "ACC_IDN_SCOPE_INSUFFICIENT".to_owned())
            );
            let expected = format!(
                "Bearer error=\"insufficient_scope\", scope=\"{scope}\", \
                 resource_metadata=\"{METADATA_ADDRESS}\""
            );
            assert_eq!(reply.header("www-authenticate"), Some(expected.as_str()));
        }
    });
}
