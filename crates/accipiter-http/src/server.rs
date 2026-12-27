//! Listening: the socket of a door, TLS when it terminates it, and HTTP/2 and HTTP/1.1 on
//! each connection (API-1.4, API-2.1, API-2.2), within the limits of a connection (API-2.12) and of
//! a client that takes no data (LIM-7.3), until the program stops (ADM-10.3).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::Clock;
use axum::Router;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::activity::{Activity, First, HANDSHAKE_LIMIT, first_of};
use crate::connections::{Listener, MAXIMUM_CONNECTIONS, Phase, Phases, serve_connections};
use crate::linger::Lingering;
use crate::settings::TlsIdentity;
use crate::tls::{TlsError, acceptor};
use crate::watched::Watched;

/// A door cannot listen.
#[derive(Debug)]
pub enum OpenError {
    /// The certificate or the key cannot be used.
    Tls(TlsError),
    /// The address cannot be listened on.
    Listen(io::Error),
}

/// The socket a door listens on, with its TLS when the door terminates it.
pub struct Socket {
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
}

/// How a door answers the connections of its socket.
pub struct Answering<R> {
    /// The clock that measures how long a client takes no data.
    pub clock: Arc<dyn Clock>,
    /// How long a client may take no data while there is some for it (LIM-7.3).
    pub slow_client_idle: Duration,
    /// What answers the requests of one connection, given the address of its peer and its
    /// [`Activity`].
    pub router: R,
}

impl Socket {
    /// Listens on `listen`: with `identity`, every connection is TLS 1.3 (API-2.1); without it,
    /// unencrypted (API-2.2).
    ///
    /// # Errors
    ///
    /// [`OpenError`] when the certificate or the key cannot be used, or the address cannot be
    /// listened on.
    pub async fn open(
        listen: SocketAddr,
        identity: Option<TlsIdentity>,
    ) -> Result<Self, OpenError> {
        let tls = identity.map(|identity| acceptor(&identity)).transpose();
        let tls = tls.map_err(OpenError::Tls)?;
        let listener = TcpListener::bind(listen).await.map_err(OpenError::Listen)?;
        Ok(Self { listener, tls })
    }

    /// The address the socket listens on.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of the socket.
    pub fn local_address(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts connections and answers them as `answering` says until `stop` ends. Then it closes
    /// the socket, so that a new connection is refused, gives the requests in progress up to
    /// `grace` to be answered, closing each connection after its last answer, and closes the
    /// connections left (ADM-10.3). It returns when no connection is open.
    ///
    /// A connection whose TLS handshake fails, an unencrypted one included, is closed without an
    /// answer. At most 4096 connections are open at once, a failure to accept is followed by a
    /// pause of 100 milliseconds, and a connection that passes a time limit of API-2.12 is closed
    /// without a response.
    pub async fn serve<R>(
        self,
        answering: Answering<R>,
        stop: impl Future<Output = ()>,
        grace: Duration,
    ) where
        R: Fn(SocketAddr, Arc<Activity>) -> Router + Send + Sync,
    {
        let Self { listener, tls } = self;
        serve_all(listener, tls, answering, stop, grace).await;
    }

    /// Serves, as [`serve`](Self::serve) does, the connections of `listener` instead of those of
    /// the socket, which it closes.
    pub async fn serve_from<L, R>(
        self,
        listener: L,
        answering: Answering<R>,
        stop: impl Future<Output = ()>,
        grace: Duration,
    ) where
        L: Listener + Sync,
        R: Fn(SocketAddr, Arc<Activity>) -> Router + Send + Sync,
    {
        let Self { tls, .. } = self;
        serve_all(listener, tls, answering, stop, grace).await;
    }
}

/// Accepts and serves the connections of `listener` until `stop` ends and the open ones ended,
/// at most `grace` later.
async fn serve_all<L, R>(
    listener: L,
    tls: Option<TlsAcceptor>,
    answering: Answering<R>,
    stop: impl Future<Output = ()>,
    grace: Duration,
) where
    L: Listener + Sync,
    R: Fn(SocketAddr, Arc<Activity>) -> Router + Send + Sync,
{
    let Answering {
        clock,
        slow_client_idle,
        router,
    } = answering;
    let serve = |stream, peer, phases| {
        let activity = Arc::new(Activity::new(Arc::clone(&clock), slow_client_idle));
        let router = router(peer, Arc::clone(&activity));
        serve_connection(stream, tls.clone(), router, activity, phases)
    };
    serve_connections(listener, MAXIMUM_CONNECTIONS, serve, stop, grace).await;
}

/// Serves one connection until it ends, passes a time limit of API-2.12 or the door closes it
/// (ADM-10.3); in the last two cases it is dropped, and so closed without a response.
async fn serve_connection<S>(
    stream: S,
    tls: Option<TlsAcceptor>,
    router: Router,
    activity: Arc<Activity>,
    phases: Phases,
) where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let stream = Lingering::new(stream, Arc::clone(&activity), phases.clone());
    let answered = answer_connection(stream, tls, router, &activity, &phases);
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
    router: Router,
    activity: &Arc<Activity>,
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
                serve_http(stream, router, activity, phases).await;
            }
        }
        None => serve_http(stream, router, activity, phases).await,
    }
}

/// Serves HTTP/2 or HTTP/1.1 on `stream`, as the client chooses. Once the door stops, it reads no
/// new request and ends after the answers of those in progress (ADM-10.3).
async fn serve_http<S>(stream: S, router: Router, activity: &Arc<Activity>, phases: &Phases)
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let service = Watched {
        inner: TowerToHyperService::new(router),
        activity: Arc::clone(activity),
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
