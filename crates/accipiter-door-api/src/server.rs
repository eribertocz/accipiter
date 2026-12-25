//! Listening: the socket of the door, TLS when it terminates it, and HTTP/2 and HTTP/1.1 on
//! each connection (API-1.4, API-2.1, API-2.2), within the limits of a connection (API-2.12) and of
//! a client that takes no data (LIM-7.3), until the program stops (ADM-10.3).

use std::fmt;
use std::future::{Future, pending};
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::QueryPath;
use axum::Router;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::activity::{Activity, First, HANDSHAKE_LIMIT, first_of};
use crate::connections::{Listener, MAXIMUM_CONNECTIONS, Phase, Phases, serve_connections};
use crate::handler::{Connection, Shared, handle};
use crate::linger::Lingering;
use crate::route::Version;
use crate::settings::{ApiDoorSettings, DoorSwitch, Transport};
use crate::tls::{TlsError, acceptor};
use crate::watched::Watched;

/// The door cannot start.
#[derive(Debug)]
pub enum DoorError {
    /// The certificate or the key cannot be used.
    Tls(TlsError),
    /// The address cannot be listened on.
    Listen(io::Error),
}

impl fmt::Display for DoorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tls(error) => write!(formatter, "API door: {error}"),
            Self::Listen(error) => write!(formatter, "API door: cannot listen: {error}"),
        }
    }
}

impl std::error::Error for DoorError {}

/// A door that listens on its port.
pub struct ApiDoor {
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    shared: Arc<Shared>,
}

/// Starts listening as `switch` says, with the data request path of the core `path`, whose
/// first stages answer every other route. The first check of readiness is made before it
/// returns (API-9.2).
///
/// Turned off, the door does not listen and the result is `None` (API-1.4, RDM-4.2). With
/// `tls.mode = "direct"` every connection is TLS 1.3; with `"upstream"`, the door listens
/// unencrypted on the interface of `listen` only (API-2.2).
///
/// # Errors
///
/// [`DoorError`] when the certificate or the key cannot be used, or the address cannot be
/// listened on.
pub async fn start(switch: DoorSwitch, path: Arc<QueryPath>) -> Result<Option<ApiDoor>, DoorError> {
    let DoorSwitch::On(settings) = switch else {
        return Ok(None);
    };
    let ApiDoorSettings {
        listen,
        allowed_origins,
        transport,
        metadata,
    } = settings;
    let (tls, forwarded_for) = match transport {
        Transport::Direct(identity) => (Some(acceptor(&identity).map_err(DoorError::Tls)?), None),
        Transport::Upstream {
            forwarded_for_header,
        } => (None, forwarded_for_header),
    };
    let listener = TcpListener::bind(listen).await.map_err(DoorError::Listen)?;
    path.check_readiness().await;
    let shared = Arc::new(Shared {
        path: path.first_stages(),
        query: path,
        allowed_origins,
        forwarded_for,
        metadata,
        running: Version::running(),
    });
    Ok(Some(ApiDoor {
        listener,
        tls,
        shared,
    }))
}

impl ApiDoor {
    /// The address the door listens on.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of the socket.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts and serves connections until the future is dropped, while the core checks its
    /// readiness in the background (API-9.2). A connection whose TLS handshake fails, an
    /// unencrypted one included, is closed without an answer.
    ///
    /// It holds at most 4096 connections open, pauses 100 milliseconds after a failure to accept,
    /// and closes without a response a connection that passes a time limit of API-2.12.
    pub async fn serve(self) {
        self.serve_until(pending(), Duration::ZERO).await;
    }

    /// Serves as [`serve`](Self::serve) does until `stop` ends. Then it closes its socket, so
    /// that a new connection is refused, gives the requests in progress up to `grace` to be
    /// answered, closing each connection after its last answer, and closes the connections left
    /// (ADM-10.3). It returns when no connection is open.
    pub async fn serve_until(self, stop: impl Future<Output = ()>, grace: Duration) {
        let Self {
            listener,
            tls,
            shared,
        } = self;
        serve_all(listener, tls, shared, stop, grace).await;
    }

    /// Serves, as [`serve`](Self::serve) does, the connections of `listener` instead of those of
    /// its socket, which it closes: an in-memory transport lets a test run the time limits of
    /// API-2.12 on a paused clock, with no byte in flight outside the runtime.
    pub async fn serve_from<L: Listener + Sync>(self, listener: L) {
        let Self { tls, shared, .. } = self;
        serve_all(listener, tls, shared, pending(), Duration::ZERO).await;
    }
}

/// Accepts and serves the connections of `listener` until `stop` ends and the open ones ended,
/// at most `grace` later, while the core checks its readiness.
async fn serve_all<L: Listener + Sync>(
    listener: L,
    tls: Option<TlsAcceptor>,
    shared: Arc<Shared>,
    stop: impl Future<Output = ()>,
    grace: Duration,
) {
    let _readiness = shared.query.watch_readiness();
    let slow_client_idle = shared.query.client_limits().slow_client_idle;
    let serve = |stream, peer, phases| {
        let connection = Connection {
            shared: Arc::clone(&shared),
            peer,
            activity: Arc::new(Activity::new(shared.query.clock(), slow_client_idle)),
        };
        serve_connection(stream, tls.clone(), connection, phases)
    };
    serve_connections(listener, MAXIMUM_CONNECTIONS, serve, stop, grace).await;
}

/// Serves one connection until it ends, passes a time limit of API-2.12 or the door closes it
/// (ADM-10.3); in the last two cases it is dropped, and so closed without a response.
async fn serve_connection<S>(
    stream: S,
    tls: Option<TlsAcceptor>,
    connection: Connection,
    phases: Phases,
) where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let activity = Arc::clone(&connection.activity);
    let stream = Lingering::new(stream, Arc::clone(&activity), phases.clone());
    let answered = answer_connection(stream, tls, connection, &phases);
    let served = async {
        first_of(activity.expired(), answered).await;
    };
    first_of(phases.reached(Phase::Closing), served).await;
}

/// Serves one connection, after its TLS handshake when the door terminates TLS. A handshake not
/// finished within [`HANDSHAKE_LIMIT`], or before the door stops, closes the connection.
async fn answer_connection<S>(
    stream: S,
    tls: Option<TlsAcceptor>,
    connection: Connection,
    phases: &Phases,
) where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    match tls {
        Some(acceptor) => {
            let mut accepted = None;
            let handshake = async {
                let accepting = tokio::time::timeout(HANDSHAKE_LIMIT, acceptor.accept(stream));
                accepted = accepting.await.ok().and_then(Result::ok);
            };
            first_of(phases.reached(Phase::Finishing), handshake).await;
            if let Some(stream) = accepted {
                serve_http(stream, connection, phases).await;
            }
        }
        None => serve_http(stream, connection, phases).await,
    }
}

/// Serves HTTP/2 or HTTP/1.1 on `stream`, as the client chooses. Once the door stops, it reads no
/// new request and ends after the answers of those in progress (ADM-10.3).
async fn serve_http<S>(stream: S, connection: Connection, phases: &Phases)
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let activity = Arc::clone(&connection.activity);
    let router = Router::new().fallback(handle).with_state(connection);
    let service = Watched {
        inner: TowerToHyperService::new(router),
        activity,
    };
    let builder = Builder::new(TokioExecutor::new());
    let mut serving = pin!(builder.serve_connection(TokioIo::new(stream), service));
    let served = async {
        let _closed = serving.as_mut().await;
    };
    if first_of(phases.reached(Phase::Finishing), served).await == First::Left {
        serving.as_mut().graceful_shutdown();
        let _closed = serving.await;
    }
}
