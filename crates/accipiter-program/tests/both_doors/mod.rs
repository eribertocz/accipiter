//! A user of both doors of one replica: the API door and the MCP door over the real compiler,
//! executor, sessions, audit log and receipts.

#![allow(dead_code, reason = "each test uses a part of the helpers")]

#[path = "../../../accipiter-door-mcp/tests/common/conforms.rs"]
pub mod conforms;
pub mod fixture;

use std::net::SocketAddr;
use std::time::Duration;

use accipiter_contracts::base64;
use serde_json::{Value, json};

use crate::isolation_support::exchanges::{Answer, Call, send};
use crate::isolation_support::lake::Fixture;
use crate::isolation_support::{Clients, Replica};
use crate::lanes_support;

/// The scopes of the reader.
pub const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];

/// A user of the replica at both doors.
pub struct User {
    pub api: SocketAddr,
    pub mcp: SocketAddr,
    pub api_token: String,
    pub mcp_token: String,
}

/// The replica of `test` over `fixture`, with the lanes of both doors.
pub fn replica_over(
    test: &str,
    requests_per_minute: Option<u64>,
    fixture: &Fixture,
) -> Option<Replica> {
    replica_for(test, requests_per_minute, fixture, Clients::default())
}

/// As [`replica_over`], for `clients`.
pub fn replica_for(
    test: &str,
    requests_per_minute: Option<u64>,
    fixture: &Fixture,
    clients: Clients,
) -> Option<Replica> {
    let mut settings = lanes_support::settings(&["screen", "agents"], Duration::from_secs(30));
    if let Some(limit) = requests_per_minute {
        let agents = &mut settings.lanes[1].1;
        agents.limits.requests_per_minute = std::num::NonZeroU64::new(limit).unwrap();
    }
    let (replica, _) = lanes_support::replica_for(test, &settings, fixture, clients)?;
    Some(replica)
}

impl User {
    /// The user `subject` of the region NORTH, with `scopes`.
    pub fn new(replica: &Replica, subject: &str, scopes: &[&str]) -> Self {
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
    pub fn api(
        &self,
        method: &str,
        path: &str,
        ticket: Option<&str>,
        body: Option<&Value>,
    ) -> Value {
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

    /// The whole answer to the method `method` of the protocol, whose status is 200.
    pub fn answer(&self, method: &str, mut params: Value) -> Answer {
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
        answer
    }

    /// The result of the method `method` of the protocol.
    pub fn protocol(&self, method: &str, params: Value) -> Value {
        self.answer(method, params).json()["result"].clone()
    }

    /// The whole result of the tool `name`.
    pub fn result(&self, name: &str, arguments: Value) -> Value {
        let mut params = json!({"name": name});
        params["arguments"] = arguments;
        self.protocol("tools/call", params)
    }

    /// The document that the tool `name` answers, which meets its schema.
    pub fn tool(&self, name: &str, arguments: Value) -> Value {
        let result = self.result(name, arguments);
        let document = result["structuredContent"].clone();
        if result.get("isError").is_none() {
            conforms::check(&self.declared(name)["outputSchema"], &document, name);
        }
        document
    }

    /// The declaration of the tool `name`.
    pub fn declared(&self, name: &str) -> Value {
        let tools = self.protocol("tools/list", json!({}))["tools"].clone();
        let tools = tools.as_array().unwrap().clone();
        tools.into_iter().find(|tool| tool["name"] == name).unwrap()
    }
}

/// The payload of the compact JWS `receipt`.
pub fn payload(receipt: &Value) -> Value {
    let encoded = receipt.as_str().unwrap().split('.').nth(1).unwrap();
    let bytes = base64::decode(encoded, base64::Encoding::UrlUnpadded).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
