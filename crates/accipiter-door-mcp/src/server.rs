//! The start of the door and its service: the socket of its settings, answered by its handler
//! until the program stops (MCP-2.1, API-2.2, ADM-10.3).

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
use crate::settings::McpDoorSettings;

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
            Self::Tls(error) => write!(formatter, "MCP door: {error}"),
            Self::Listen(error) => write!(formatter, "MCP door: cannot listen: {error}"),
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
pub struct McpDoor {
    socket: Socket,
    shared: Arc<Shared>,
}

/// Starts listening as `settings` says, over the request path `path` of the core, the one of the
/// API door: both count in the same brake and in the same places (MCP-2.2b, LIM-10.1). The API
/// door checks its readiness.
///
/// With `tls.mode = "direct"` every connection is TLS 1.3; with `"upstream"`, the door listens
/// unencrypted on the interface of `listen` only (MCP-2.1, API-2.2). A door turned off is not
/// started (MCP-1.5).
///
/// # Errors
///
/// [`DoorError`] when the certificate or the key cannot be used, or the address cannot be
/// listened on.
pub async fn start(settings: McpDoorSettings, path: Arc<QueryPath>) -> Result<McpDoor, DoorError> {
    let McpDoorSettings {
        listen,
        allowed_origins,
        transport,
        metadata,
        tools_ttl,
        inline,
    } = settings;
    let (identity, forwarded_for) = match transport {
        Transport::Direct(identity) => (Some(identity), None),
        Transport::Upstream {
            forwarded_for_header,
        } => (None, forwarded_for_header),
    };
    let socket = Socket::open(listen, identity).await?;
    let shared = Arc::new(Shared {
        identity: path.first_stages(),
        path,
        allowed_origins,
        forwarded_for,
        metadata,
        tools_ttl,
        inline,
    });
    Ok(McpDoor { socket, shared })
}

impl McpDoor {
    /// The address the door listens on.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of the socket.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.socket.local_address()
    }

    /// Accepts and serves connections until the future is dropped, within the limits of a
    /// connection of API-2.12.
    pub async fn serve(self) {
        self.serve_until(pending(), Duration::ZERO).await;
    }

    /// Serves as [`serve`](Self::serve) does until `stop` ends. Then it closes its socket, gives
    /// the requests in progress up to `grace` to be answered, and closes the connections left
    /// (ADM-10.3). It returns when no connection is open.
    pub async fn serve_until(self, stop: impl Future<Output = ()>, grace: Duration) {
        let Self { socket, shared } = self;
        socket.serve(answering(&shared), stop, grace).await;
    }

    /// Serves, as [`serve`](Self::serve) does, the connections of `listener` instead of those of
    /// its socket, which it closes: with an in-memory transport no byte leaves the process
    /// (TST-2.13).
    pub async fn serve_from<L: Listener + Sync>(self, listener: L) {
        let Self { socket, shared } = self;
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
        clock: shared.path.clock(),
        slow_client_idle: shared.path.client_limits().slow_client_idle,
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
