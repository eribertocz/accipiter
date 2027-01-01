//! The start of the door and its service: the socket of its settings, answered by its handler
//! until the program stops (API-1.4, API-2.2, ADM-10.3).

use std::fmt;
use std::future::{Future, pending};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::QueryPath;
use accipiter_http::{Activity, Answering, Listener, OpenError, Socket, TlsError, Transport};
use axum::Router;

use crate::handler::{Connection, Shared, handle};
use crate::route::Version;
use crate::settings::{ApiDoorSettings, DoorSwitch};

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

impl From<OpenError> for DoorError {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Tls(error) => Self::Tls(error),
            OpenError::Listen(error) => Self::Listen(error),
        }
    }
}

/// A door that listens on its port.
pub struct ApiDoor {
    socket: Socket,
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
        held_bytes,
    } = *settings;
    let (identity, forwarded_for) = match transport {
        Transport::Direct(identity) => (Some(identity), None),
        Transport::Upstream {
            forwarded_for_header,
        } => (None, forwarded_for_header),
    };
    let socket = Socket::open(listen, identity).await?;
    path.check_readiness().await;
    let shared = Arc::new(Shared {
        path: path.first_stages(),
        query: path,
        allowed_origins,
        forwarded_for,
        metadata,
        held_bytes,
        running: Version::running(),
    });
    Ok(Some(ApiDoor { socket, shared }))
}

impl ApiDoor {
    /// The address the door listens on.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of the socket.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.socket.local_address()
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
        let Self { socket, shared } = self;
        let _readiness = shared.query.watch_readiness();
        socket.serve(answering(&shared), stop, grace).await;
    }

    /// Serves, as [`serve`](Self::serve) does, the connections of `listener` instead of those of
    /// its socket, which it closes: an in-memory transport lets a test run the time limits of
    /// API-2.12 on a paused clock, with no byte in flight outside the runtime.
    pub async fn serve_from<L: Listener + Sync>(self, listener: L) {
        let Self { socket, shared } = self;
        let _readiness = shared.query.watch_readiness();
        let answering = answering(&shared);
        socket
            .serve_from(listener, answering, pending(), Duration::ZERO)
            .await;
    }
}

/// How the door answers each connection: with its one handler, which knows what `shared` holds.
fn answering(
    shared: &Arc<Shared>,
) -> Answering<impl Fn(SocketAddr, Arc<Activity>) -> Router + Send + Sync + use<>> {
    let shared = Arc::clone(shared);
    Answering {
        clock: shared.query.clock(),
        slow_client_idle: shared.query.client_limits().slow_client_idle,
        router: move |peer, activity| {
            let connection = Connection {
                shared: Arc::clone(&shared),
                peer,
                activity,
            };
            Router::new().fallback(handle).with_state(connection)
        },
    }
}
