//! An in-process MCP door over the test components of the API door, and a client that speaks
//! HTTP/1.1 to it.

#![cfg(test)]
#![allow(
    dead_code,
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]

#[path = "../../../accipiter-door-api/tests/common/cache.rs"]
mod cache;
#[path = "../../../accipiter-door-api/tests/common/catalog.rs"]
mod catalog;
pub mod conforms;
#[path = "../../../accipiter-door-api/tests/common/counts.rs"]
pub mod counts;
#[path = "../../../accipiter-door-api/tests/common/data.rs"]
mod data;
#[path = "../../../accipiter-door-api/tests/common/discover.rs"]
mod discover;
#[path = "../../../accipiter-door-api/tests/common/history.rs"]
mod history;
#[path = "../../../accipiter-door-api/tests/common/kept.rs"]
mod kept;
#[path = "../../../accipiter-door-api/tests/common/limits.rs"]
mod limits;
pub mod memory;
#[path = "../../../accipiter-door-api/tests/common/parents.rs"]
pub mod parents;
#[path = "../../../accipiter-door-api/tests/common/reading.rs"]
mod reading;
#[path = "../../../accipiter-door-api/tests/common/registry.rs"]
mod registry;
mod rows;
#[path = "../../../accipiter-door-api/tests/common/sessions.rs"]
mod sessions;
#[path = "../../../accipiter-door-api/tests/common/statuses.rs"]
mod statuses;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::common::Door;
use accipiter_core::interfaces::{AuditEvent, PortFuture};
use accipiter_core::{
    AccessToken, ClientLimits, Components, EventSink, Identity, IdentityRecord, IdentityRejection,
    IssuerId, Lane, ProofContext, QueryPath, RequestPath, Scope, SeededRandomness, Subject,
    TestClock, TokenValidator, UserType, UtcTimestamp, ValidatedIdentity,
};
use accipiter_door_mcp::{InlineLimits, McpDoorSettings, start};
use accipiter_http::{AllowedOrigins, ResourceMetadata, Transport};
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;

pub use catalog::TestCatalogs;
pub use data::{Behavior, Data};
pub use discover::TestDiscover;
pub use registry::TestRegistry;
pub use rows::{Answered, Ask, Row};

/// What the modules shared with the tests of the API door take from their parent.
pub const SESSION_ID: &str = "0193a1b0-1111-7222-8333-444455556666";
pub const PRESENTED_ID: &str = "0193a1b0-0000-7222-8333-444455556666";
pub const CLOSED_TICKET: &str = "closed-ticket";

/// The resource identifier of the door under test, and the first address of its metadata.
pub const RESOURCE: &str = "https://accipiter.test.example:8444/mcp";
pub const METADATA_ADDRESS: &str =
    "https://accipiter.test.example:8444/.well-known/oauth-protected-resource/mcp";
pub const ALLOWED_ORIGIN: &str = "https://ceyx.company.example";

/// A token for the MCP door, and one for the API door, of the same user.
pub const MCP_TOKEN: &str = "test-token-mcp";
pub const API_TOKEN: &str = "test-token-api";

/// The version of the protocol the door speaks, and the members of `_meta` of a request.
pub const VERSION: &str = "2026-07-28";
pub const VERSION_MEMBER: &str = "io.modelcontextprotocol/protocolVersion";
pub const CAPABILITIES_MEMBER: &str = "io.modelcontextprotocol/clientCapabilities";

/// The test identity: each of the two tokens at its door.
struct TestIdentity;

impl TokenValidator for TestIdentity {
    fn validate(
        &self,
        token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        validated(Door::Api, token)
    }

    fn validate_at<'a>(
        &'a self,
        door: Door,
        token: &'a AccessToken,
        _proof: Option<&'a ProofContext>,
        _now: UtcTimestamp,
    ) -> PortFuture<'a, Result<ValidatedIdentity, IdentityRejection>> {
        Box::pin(async move { validated(door, token) })
    }
}

fn validated(door: Door, token: &AccessToken) -> Result<ValidatedIdentity, IdentityRejection> {
    match (door, token.expose()) {
        (Door::Mcp, MCP_TOKEN) | (Door::Api, API_TOKEN) => Ok(ValidatedIdentity {
            identity: identity(),
            events: Vec::new(),
        }),
        (Door::Mcp, limited) if limited.starts_with(MCP_TOKEN) => Ok(ValidatedIdentity {
            identity: Identity {
                scopes: scopes_of(limited),
                ..identity()
            },
            events: Vec::new(),
        }),
        (_, MCP_TOKEN | API_TOKEN) => Err(IdentityRejection::AudienceMismatch),
        _ => Err(IdentityRejection::SignatureInvalid),
    }
}

/// A token for the MCP door with only these scopes.
pub fn token_with(scopes: &[Scope]) -> String {
    let names: Vec<&str> = scopes.iter().map(|scope| scope.name()).collect();
    format!("{MCP_TOKEN} only {}", names.join(" "))
}

/// The scopes of a token of [`token_with`].
fn scopes_of(token: &str) -> BTreeSet<Scope> {
    let named = |scope: &Scope| token.split(' ').any(|name| name == scope.name());
    Scope::ALL.into_iter().filter(named).collect()
}

/// The user of the door under test.
pub fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("alice".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("agents".to_owned()),
        scopes: BTreeSet::from(Scope::ALL),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

struct NoEvents;

impl EventSink for NoEvents {
    fn record(&self, _record: &IdentityRecord) {}
}

/// A door that runs in the current runtime.
pub struct Running {
    pub address: SocketAddr,
    pub path: Arc<QueryPath>,
    pub data: Data,
}

/// The settings of the door under test, unencrypted.
pub fn settings() -> McpDoorSettings {
    let servers = ["https://login.company.example".to_owned()];
    McpDoorSettings {
        listen: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: AllowedOrigins::new(vec![ALLOWED_ORIGIN.to_owned()]).unwrap(),
        transport: Transport::Upstream {
            forwarded_for_header: None,
        },
        metadata: ResourceMetadata::new(RESOURCE, &servers, Some("Accipiter test")).unwrap(),
        tools_ttl: Duration::from_secs(90),
        inline: InlineLimits {
            max_rows: 500,
            max_bytes: 256 * 1024,
        },
    }
}

/// A request path with the test components, whose clients have the limits `limits`.
pub fn path(limits: ClientLimits) -> (Arc<QueryPath>, Data, Arc<TestClock>) {
    let now = UtcTimestamp::from_unix_nanoseconds(1_800_000_000_000_000_000);
    let clock = Arc::new(TestClock::new(now));
    let first = RequestPath::new(Components {
        clock: clock.clone(),
        randomness: Arc::new(SeededRandomness::new(7)),
        validator: Arc::new(TestIdentity),
        events: Arc::new(NoEvents),
        development: None,
    });
    let (components, data) = Data::new(clock.clone());
    let path = QueryPath::new(Arc::new(first), components).with_client_limits(limits);
    (Arc::new(path), data, clock)
}

/// Runs `test` with a door of its own.
pub fn with_door<T>(test: impl AsyncFnOnce(Running) -> T) -> T {
    with_limits(ClientLimits::default(), test)
}

/// Runs `test` with a door whose clients have the limits `limits`.
pub fn with_limits<T>(limits: ClientLimits, test: impl AsyncFnOnce(Running) -> T) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (path, data, _) = path(limits);
        let door = start(settings(), Arc::clone(&path)).await.unwrap();
        let address = door.local_address().unwrap();
        tokio::spawn(door.serve());
        test(Running {
            address,
            path,
            data,
        })
        .await
    })
}

impl Running {
    /// The answer to `request`, over a new connection.
    pub async fn send(&self, request: Request<String>) -> Reply {
        let stream = TcpStream::connect(self.address).await.unwrap();
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(connection);
        let (parts, body) = sender.send_request(request).await.unwrap().into_parts();
        let body = to_bytes(Body::new(body), usize::MAX).await.unwrap();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: body.to_vec(),
        }
    }

    /// The answer to `ask`.
    pub async fn ask(&self, ask: &Ask) -> Reply {
        self.send(ask.request()).await
    }

    /// The answer of the tool `name` to `arguments`, which it has.
    pub async fn call(&self, name: &str, arguments: Value) -> Value {
        let reply = self.ask(&Ask::call(name, arguments)).await;
        assert_eq!(reply.status, 200, "{name}: {:?}", reply.json());
        reply.json()["result"].clone()
    }

    /// The declaration of the tool `name`.
    pub async fn tool(&self, name: &str) -> Value {
        let listed = self.ask(&Ask::new("tools/list", json!({}))).await.json();
        let tools = listed["result"]["tools"].as_array().unwrap().clone();
        tools.into_iter().find(|tool| tool["name"] == name).unwrap()
    }

    /// The code, the purpose and the action of each end record, and what else was recorded.
    pub fn records(&self) -> Vec<(String, String, Option<&'static str>)> {
        let events = self.data.audit.events();
        let ended = events.iter().map(|event| match event {
            AuditEvent::RequestEnd(end) => {
                let context = &end.context;
                assert_eq!(context.door, Door::Mcp);
                assert_eq!(context.session_id, None);
                let accipiter_core::interfaces::Status::Error { code } = &end.status else {
                    panic!("{end:?}");
                };
                let purpose = format!("{:?}", context.purpose);
                (code.clone().into_owned(), purpose, context.action)
            }
            other => (format!("{other:?}"), String::new(), None),
        });
        ended.collect()
    }
}

/// A response, read whole.
#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    /// The value of the header `name`, if there is one.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    /// The body, as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// Its status and the code of its error, whatever its form.
    pub fn answered(&self) -> Answered {
        let status = self.status.as_u16();
        let body = self.json();
        let code = match self.header("content-type") {
            Some("application/problem+json") => body["code"].as_str().unwrap().to_owned(),
            Some("application/json") => body["error"]["code"].to_string(),
            other => panic!("{other:?}"),
        };
        (status, code)
    }
}
