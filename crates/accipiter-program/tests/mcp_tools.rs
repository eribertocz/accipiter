//! The tools of the MCP door beside the functions of the API door, over the same replica: the
//! real compiler, the real executor, the real sessions, audit log and receipts (MCP-1.1, MCP-3.8).

#![cfg(test)]

#[path = "../../accipiter-door-mcp/tests/common/conforms.rs"]
mod conforms;
#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::net::SocketAddr;
use std::time::Duration;

use accipiter_contracts::base64;
use discover_fixture::DISCOVER;
use isolation_support::Replica;
use isolation_support::exchanges::{Call, send};
use serde_json::{Value, json};

/// The scopes of the reader.
#[cfg(test)]
const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];

/// A user of the replica at both doors.
#[cfg(test)]
struct User {
    api: SocketAddr,
    mcp: SocketAddr,
    api_token: String,
    mcp_token: String,
}

/// The replica of `test`, with the lanes of both doors.
#[cfg(test)]
fn replica(test: &str, requests_per_minute: Option<u64>) -> Option<Replica> {
    let mut settings = lanes_support::settings(&["screen", "agents"], Duration::from_secs(30));
    if let Some(limit) = requests_per_minute {
        let agents = &mut settings.lanes[1].1;
        agents.limits.requests_per_minute = std::num::NonZeroU64::new(limit).unwrap();
    }
    let (replica, _) = lanes_support::replica_over(test, &settings, &DISCOVER)?;
    Some(replica)
}

#[cfg(test)]
impl User {
    fn new(replica: &Replica, subject: &str, scopes: &[&str]) -> Self {
        let identity = json!({"subject": subject, "scopes": scopes, "roles": ["analyst"],
                              "attributes": {"region": "NORTH"}});
        Self {
            api: replica.address,
            mcp: replica.mcp,
            api_token: replica.token(subject, scopes, "NORTH"),
            mcp_token: replica.mcp_token(&identity),
        }
    }

    /// The JSON that the API door answers.
    fn api(&self, method: &str, path: &str, ticket: Option<&str>, body: Option<&Value>) -> Value {
        let body = body.map(Value::to_string);
        let mut call = Call::new(method, path, Some(&self.api_token));
        call.ticket = ticket;
        call.body = body.as_deref();
        let answer = send(self.api, &call);
        if answer.header("content-type") == Some("application/jose") {
            return json!(answer.text());
        }
        let mut document = answer.json();
        if answer.header("content-type") == Some("application/problem+json") {
            // What the form of a problem adds to the document of an error (ERR-3.1).
            let members = document.as_object_mut().unwrap();
            members.retain(|name, _| !["status", "title", "type"].contains(&name.as_str()));
        }
        document
    }

    /// The result of the method `method` of the protocol.
    fn protocol(&self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        });
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        let body = json!({"id": 1, "jsonrpc": "2.0", "method": method, "params": params});
        let body = body.to_string();
        let mut call = Call::new("POST", "/mcp", Some(&self.mcp_token)).with_body(&body);
        let others = [
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", method),
            ("Mcp-Name", &name),
        ];
        call.others = &others;
        let answer = send(self.mcp, &call);
        assert_eq!(answer.status, 200, "{method} {name}: {}", answer.text());
        answer.json()["result"].clone()
    }

    /// The whole result of the tool `name`.
    fn result(&self, name: &str, arguments: Value) -> Value {
        let mut params = json!({"name": name});
        params["arguments"] = arguments;
        self.protocol("tools/call", params)
    }

    /// The document that the tool `name` answers, which meets its schema.
    fn tool(&self, name: &str, arguments: Value) -> Value {
        let result = self.result(name, arguments);
        let document = result["structuredContent"].clone();
        if result.get("isError").is_none() {
            conforms::check(&self.declared(name)["outputSchema"], &document, name);
        }
        document
    }

    fn declared(&self, name: &str) -> Value {
        let tools = self.protocol("tools/list", json!({}))["tools"].clone();
        let tools = tools.as_array().unwrap().clone();
        tools.into_iter().find(|tool| tool["name"] == name).unwrap()
    }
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

/// The payload of the compact JWS `receipt`.
#[cfg(test)]
fn payload(receipt: &Value) -> Value {
    let encoded = receipt.as_str().unwrap().split('.').nth(1).unwrap();
    let bytes = base64::decode(encoded, base64::Encoding::UrlUnpadded).unwrap();
    serde_json::from_slice(&bytes).unwrap()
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
