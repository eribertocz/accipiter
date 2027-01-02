//! An in-process API door with a test identity, a test clock and a recording event sink, and a
//! client that speaks HTTP/1.1 or HTTP/2 to it.

#![cfg(test)]
#![allow(
    dead_code,
    reason = "each test file uses only part of the shared helpers"
)]

pub mod cache;
mod catalog;
pub mod counts;
mod data;
mod discover;
mod history;
mod job_stores;
mod kept;
mod limits;
pub mod memory;
pub mod parents;
mod reading;
mod registry;
mod sessions;
mod statuses;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use accipiter_core::{
    AccessToken, Components, DevelopmentTokenIssuer, EventSink, Identity, IdentityRecord,
    IdentityRejection, IssuerId, JobSettings, Lane, ProofContext, QueryPath, RequestPath, Scope,
    SeededRandomness, Subject, TestClock, TokenScheme, TokenValidator, UserType, UtcTimestamp,
    ValidatedIdentity,
};
use accipiter_door_api::{ApiDoorSettings, DoorSwitch, start};
use accipiter_http::{
    AllowedOrigins, ForwardedForHeader, ResourceMetadata, TlsIdentity, Transport,
};
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore, SupportedProtocolVersion};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use catalog::{TEST_CATALOG_VERSION, TestCatalogs};
#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use data::{Behavior, Data, TEST_KID, TEST_RECEIPT_ID, batch, test_audit_link};
#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use discover::{DESCRIBED_FIELD, EXPLANATION, TestDiscover, VALUES_MAX};
#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use job_stores::{JOBS, MemoryJobs, MemoryKeys};
#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use registry::{INVALID_MODEL, TestRegistry, version_of};

pub const CERTIFICATE: &[u8] = include_bytes!("../fixtures/test-certificate.pem");
pub const PRIVATE_KEY: &[u8] = include_bytes!("../fixtures/test-key.pem");

/// Whether the tests run in the binary `plain_http_on_one_computer`, where the door serves an
/// installation with plain HTTP on one computer (API-2.2a). Every other binary uses HTTPS.
const ONE_COMPUTER: bool = matches!(
    env!("CARGO_CRATE_NAME").as_bytes(),
    b"plain_http_on_one_computer"
);

/// The origin of the address of the door under test.
pub const RESOURCE: &str = if ONE_COMPUTER {
    "http://localhost:8443"
} else {
    "https://accipiter.test.example"
};
/// [`RESOURCE`] with the path of the protected resource metadata.
pub const METADATA_ADDRESS: &str = if ONE_COMPUTER {
    "http://localhost:8443/.well-known/oauth-protected-resource"
} else {
    "https://accipiter.test.example/.well-known/oauth-protected-resource"
};
pub const ALLOWED_ORIGIN: &str = "https://ceyx.company.example";

/// A token with `accipiter:query` only.
pub const QUERY_TOKEN: &str = "test-token-query";
/// A token with `accipiter:query` only, of another subject.
pub const OTHER_QUERY_TOKEN: &str = "test-token-query-other";
/// A token with every scope.
pub const ALL_TOKEN: &str = "test-token-all";
/// A token with no scope.
pub const NO_SCOPE_TOKEN: &str = "test-token-none";
/// The start of a token with exactly the scopes it lists ([`token_with`]).
const SCOPES_TOKEN: &str = "test-token-scopes";

/// A token with exactly `scopes`.
pub fn token_with(scopes: &[Scope]) -> String {
    let short = |scope: &Scope| scope.name().replace("accipiter:", "-");
    let listed: String = scopes.iter().map(short).collect();
    format!("{SCOPES_TOKEN}{listed}")
}

/// The scopes [`token_with`] listed in `token`.
fn scopes_of(token: &str) -> Vec<Scope> {
    let listed = token.trim_start_matches(SCOPES_TOKEN).split('-');
    listed
        .filter_map(|name| Scope::from_name(&format!("accipiter:{name}")))
        .collect()
}

/// A token invalid by its signature.
pub const FORGED_SIGNATURE: &str = "test-token-forged-signature";
/// A token invalid by its audience.
pub const OTHER_AUDIENCE: &str = "test-token-other-audience";

/// A token with the one scope `accipiter:admin` (ADM-1.1).
pub const ADMIN_TOKEN: &str = "test-token-admin";
/// A token with the one scope `accipiter:operate`.
pub const OPERATE_TOKEN: &str = "test-token-operate";
/// A token of another administrator, `bob`, with the one scope `accipiter:admin`.
pub const OTHER_ADMIN_TOKEN: &str = "test-token-admin-other";

/// A token valid only with the `DPoP` scheme and the one proof [`DPOP_PROOF`], bound to
/// `POST /v1/query` of the test resource.
pub const DPOP_TOKEN: &str = "test-token-dpop";
/// The one proof [`DPOP_TOKEN`] accepts.
pub const DPOP_PROOF: &str = "test-proof";

/// Whether `proof` is what [`DPOP_TOKEN`] requires.
fn is_bound(proof: Option<&ProofContext>) -> bool {
    proof.is_some_and(|proof| {
        proof.scheme() == TokenScheme::Dpop
            && proof.expose_proofs() == [DPOP_PROOF]
            && proof.method() == "POST"
            && proof.uri() == format!("{RESOURCE}/v1/query")
    })
}

/// The test identity: a fixed table of invented tokens.
struct TestIdentity;

impl TokenValidator for TestIdentity {
    fn validate(
        &self,
        token: &AccessToken,
        proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        let scopes: &[Scope] = match token.expose() {
            QUERY_TOKEN => &[Scope::Query],
            OTHER_QUERY_TOKEN => {
                let mut identity = identity(&[Scope::Query]);
                identity.subject = Subject::new("bob".to_owned()).unwrap();
                return Ok(ValidatedIdentity {
                    identity,
                    events: Vec::new(),
                });
            }
            ADMIN_TOKEN => &[Scope::Admin],
            OPERATE_TOKEN => &[Scope::Operate],
            OTHER_ADMIN_TOKEN => {
                let mut identity = identity(&[Scope::Admin]);
                identity.subject = Subject::new("bob".to_owned()).unwrap();
                return Ok(ValidatedIdentity {
                    identity,
                    events: Vec::new(),
                });
            }
            DPOP_TOKEN if is_bound(proof) => &[Scope::Query],
            DPOP_TOKEN => return Err(IdentityRejection::SenderProofInvalid),
            ALL_TOKEN => &Scope::ALL,
            NO_SCOPE_TOKEN => &[],
            FORGED_SIGNATURE => return Err(IdentityRejection::SignatureInvalid),
            OTHER_AUDIENCE => return Err(IdentityRejection::AudienceMismatch),
            listed if listed.starts_with(SCOPES_TOKEN) => {
                return Ok(ValidatedIdentity {
                    identity: identity(&scopes_of(listed)),
                    events: Vec::new(),
                });
            }
            _ => return Err(IdentityRejection::TokenMalformed),
        };
        Ok(ValidatedIdentity {
            identity: identity(scopes),
            events: Vec::new(),
        })
    }
}

pub fn identity(scopes: &[Scope]) -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("alice".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: scopes.iter().copied().collect(),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    }
}

/// The event sink of the tests: it keeps every record.
#[derive(Default)]
pub struct Recorded(Mutex<Vec<IdentityRecord>>);

impl EventSink for Recorded {
    fn record(&self, record: &IdentityRecord) {
        self.0.lock().unwrap().push(record.clone());
    }
}

impl Recorded {
    pub fn records(&self) -> Vec<IdentityRecord> {
        self.0.lock().unwrap().clone()
    }

    pub fn codes(&self) -> Vec<&'static str> {
        self.records().iter().map(|record| record.code).collect()
    }
}

/// How the door under test listens.
#[derive(Clone, Copy)]
pub enum Mode {
    /// TLS 1.3, terminated by the door; without TLS with plain HTTP on one computer.
    Direct,
    /// Unencrypted, behind equipment; with the forwarded header, if any.
    Upstream(Option<&'static str>),
}

/// A running door.
pub struct Harness {
    pub address: SocketAddr,
    pub clock: Arc<TestClock>,
    pub events: Arc<Recorded>,
    pub data: Data,
    tls: bool,
}

/// The settings of a door in `mode`, listening on `listen`.
pub fn settings(mode: Mode, listen: SocketAddr) -> ApiDoorSettings {
    settings_for(mode, listen, RESOURCE, Some("Accipiter test"))
}

/// The settings of a door in `mode`, listening on `listen`, for `resource` named
/// `resource_name`.
pub fn settings_for(
    mode: Mode,
    listen: SocketAddr,
    resource: &str,
    resource_name: Option<&str>,
) -> ApiDoorSettings {
    let transport = match mode {
        Mode::Direct if ONE_COMPUTER => Transport::Upstream {
            forwarded_for_header: None,
        },
        Mode::Direct => {
            Transport::Direct(TlsIdentity::new(CERTIFICATE.to_vec(), PRIVATE_KEY.to_vec()))
        }
        Mode::Upstream(header) => Transport::Upstream {
            forwarded_for_header: header.map(|name| ForwardedForHeader::new(name).unwrap()),
        },
    };
    let metadata = if ONE_COMPUTER {
        ResourceMetadata::on_one_computer
    } else {
        ResourceMetadata::new
    };
    ApiDoorSettings {
        listen,
        allowed_origins: AllowedOrigins::new(vec![ALLOWED_ORIGIN.to_owned()]).unwrap(),
        transport,
        metadata: metadata(
            resource,
            &["https://login.company.example".to_owned()],
            resource_name,
        )
        .unwrap(),
        held_bytes: accipiter_door_api::DEFAULT_HELD_BYTES,
    }
}

/// The data request path of the core with the test identity, a test clock, a recording sink and
/// the test components.
pub fn query_path() -> Arc<QueryPath> {
    let (path, clock, _) = request_path_with(None);
    let (components, _) = Data::new(clock);
    Arc::new(QueryPath::new(path, components))
}

/// The request path of [`request_path`], with the test issuer `development`.
pub fn request_path_with(
    development: Option<Arc<dyn DevelopmentTokenIssuer>>,
) -> (Arc<RequestPath>, Arc<TestClock>, Arc<Recorded>) {
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        1_800_000_000_000_000_000,
    )));
    let events = Arc::new(Recorded::default());
    let path = RequestPath::new(Components {
        clock: clock.clone(),
        randomness: Arc::new(SeededRandomness::new(7)),
        validator: Arc::new(TestIdentity),
        events: events.clone(),
        development,
    });
    (Arc::new(path), clock, events)
}

/// A current-thread runtime with I/O and time.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

impl Harness {
    /// Starts a door in `mode` on a free port of the loopback interface, in its own thread.
    pub fn start(mode: Mode) -> Self {
        Self::start_for(mode, RESOURCE, Some("Accipiter test"))
    }

    /// Starts a door in `mode` for `resource` named `resource_name`.
    pub fn start_for(mode: Mode, resource: &str, resource_name: Option<&str>) -> Self {
        let settings = settings_for(
            mode,
            "127.0.0.1:0".parse().unwrap(),
            resource,
            resource_name,
        );
        Self::launch(settings, None, |path| path)
    }

    /// Starts an unencrypted door in development mode, with the test issuer `development`.
    pub fn start_development(development: Arc<dyn DevelopmentTokenIssuer>) -> Self {
        let listen = "127.0.0.1:0".parse().unwrap();
        let settings = settings_for(Mode::Upstream(None), listen, RESOURCE, None);
        Self::launch(settings, Some(development), |path| path)
    }

    /// Starts a door that offers jobs and idempotency keys, in the stores it gives; its jobs have
    /// `settings`, and it holds `held_bytes` of an `arrow` result (JOB-1.6, API-3.5).
    pub fn start_with_jobs(
        settings: &JobSettings,
        held_bytes: usize,
    ) -> (Self, Arc<MemoryJobs>, Arc<MemoryKeys>) {
        let (jobs, keys) = (
            Arc::new(MemoryJobs::default()),
            Arc::new(MemoryKeys::default()),
        );
        let (store, kept) = (Arc::clone(&jobs), Arc::clone(&keys));
        let door = ApiDoorSettings {
            held_bytes,
            ..self::settings(Mode::Direct, "127.0.0.1:0".parse().unwrap())
        };
        let door = Self::launch(door, None, |path| {
            path.with_jobs(store, *settings).with_idempotency(kept)
        });
        (door, jobs, keys)
    }

    fn launch(
        settings: ApiDoorSettings,
        development: Option<Arc<dyn DevelopmentTokenIssuer>>,
        prepare: impl FnOnce(QueryPath) -> QueryPath,
    ) -> Self {
        let tls = matches!(settings.transport, Transport::Direct(_));
        let (path, clock, events) = request_path_with(development);
        let (components, data) = Data::new(clock.clone());
        let cache = data.cache.clone();
        let path = QueryPath::new(path, components).with_cache_administration(cache);
        let path = Arc::new(prepare(path));
        let switch = DoorSwitch::On(Box::new(settings));
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            runtime().block_on(async move {
                path.start_jobs();
                let door = start(switch, path).await.unwrap().unwrap();
                sender.send(door.local_address().unwrap()).unwrap();
                door.serve().await;
            });
        });
        let address = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        Self {
            address,
            clock,
            events,
            data,
            tls,
        }
    }

    /// Sends `request` over a new HTTP/1.1 connection.
    pub fn send(&self, request: Request<String>) -> Reply {
        runtime().block_on(async {
            let stream = TcpStream::connect(self.address).await.unwrap();
            if self.tls {
                let stream = connect_tls(stream, &[&rustls::version::TLS13], &[b"http/1.1"])
                    .await
                    .unwrap();
                http1(stream, request).await
            } else {
                http1(stream, request).await
            }
        })
    }

    /// Sends `request` over a new HTTP/1.1 or HTTP/2 connection, as `protocol` names it, and
    /// reads the body until it ends or fails.
    pub fn send_streaming(&self, request: Request<String>, protocol: &[u8]) -> Streamed {
        assert!(self.tls, "streaming tests run over TLS");
        runtime().block_on(async {
            let stream = TcpStream::connect(self.address).await.unwrap();
            let stream = connect_tls(stream, &[&rustls::version::TLS13], &[protocol])
                .await
                .unwrap();
            let response = if protocol == b"h2" {
                let (mut sender, connection) = hyper::client::conn::http2::handshake(
                    TokioExecutor::new(),
                    TokioIo::new(stream),
                )
                .await
                .unwrap();
                tokio::spawn(connection);
                sender.send_request(request).await.unwrap()
            } else {
                let (mut sender, connection) =
                    hyper::client::conn::http1::handshake(TokioIo::new(stream))
                        .await
                        .unwrap();
                tokio::spawn(connection);
                sender.send_request(request).await.unwrap()
            };
            let (parts, body) = response.into_parts();
            let body = to_bytes(Body::new(body), usize::MAX)
                .await
                .map(|bytes| bytes.to_vec())
                .map_err(|_| ());
            Streamed {
                status: parts.status,
                headers: parts.headers,
                body,
            }
        })
    }

    /// Sends `GET path` with `headers`, without a body.
    pub fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(request("GET", path, headers, ""))
    }
}

/// A request `method path` with `headers` and `body`.
pub fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Request<String> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "accipiter.test.example");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(body.to_owned()).unwrap()
}

/// The TLS client of the tests: it trusts the test certificate only.
pub async fn connect_tls(
    stream: TcpStream,
    versions: &[&'static SupportedProtocolVersion],
    protocols: &[&[u8]],
) -> std::io::Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CERTIFICATE) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = protocols.iter().map(|protocol| protocol.to_vec()).collect();
    let name = ServerName::try_from("accipiter.test.example").unwrap();
    TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await
}

/// Sends `request` over HTTP/1.1 on `stream`.
pub async fn http1<S>(stream: S, request: Request<String>) -> Reply
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    Reply::read(sender.send_request(request).await.unwrap()).await
}

/// Sends `request` over HTTP/2 on `stream`.
pub async fn http2<S>(stream: S, request: Request<String>) -> Reply
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
    tokio::spawn(connection);
    Reply::read(sender.send_request(request).await.unwrap()).await
}

/// A response whose body may have been cut.
#[derive(Debug)]
pub struct Streamed {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The body, or `Err` when it was cut before its end.
    pub body: Result<Vec<u8>, ()>,
}

/// A response, read whole.
#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    async fn read(response: hyper::Response<hyper::body::Incoming>) -> Self {
        let (parts, body) = response.into_parts();
        let body = to_bytes(Body::new(body), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        Self {
            status: parts.status,
            headers: parts.headers,
            body,
        }
    }

    /// The value of header `name`, if it appears once.
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut values = self.headers.get_all(name).iter();
        let value = values.next()?;
        assert!(values.next().is_none(), "{name} appears more than once");
        Some(value.to_str().unwrap())
    }

    /// The problem body.
    pub fn problem(&self) -> serde_json::Value {
        assert_eq!(
            self.header("content-type"),
            Some("application/problem+json")
        );
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The code of the problem body.
    pub fn code(&self) -> String {
        self.problem()["code"].as_str().unwrap().to_owned()
    }
}

/// The header `Authorization: Bearer <token>`.
pub fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

/// The session id of every session of the test session functions, and of the presented one.
pub const SESSION_ID: &str = "0193a1b0-1111-7222-8333-444455556666";
pub const PRESENTED_ID: &str = "0193a1b0-0000-7222-8333-444455556666";

/// The ticket the test session functions treats as closed (SES-7.2).
pub const CLOSED_TICKET: &str = "closed-ticket";
