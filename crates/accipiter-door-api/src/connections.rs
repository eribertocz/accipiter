//! Accepting connections: at most [`MAXIMUM_CONNECTIONS`] open at once, and a pause after a
//! failure to accept (API-2.12). A stop closes the listener, lets the open connections end, and
//! closes those left after its grace period (ADM-10.3).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};

use crate::activity::first_of;
use crate::client_stream::ClientStream;

/// The largest number of connections the door holds open at once (API-2.12) **[Default]**.
pub(crate) const MAXIMUM_CONNECTIONS: u32 = 4096;

/// The pause after a failure to accept a connection, before the next accept (API-2.12)
/// **[Default]**.
pub(crate) const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// Something that accepts connections: the socket of the door, or an in-memory transport whose
/// time a test controls (see [`ApiDoor::serve_from`](crate::ApiDoor::serve_from)).
pub trait Listener {
    /// One accepted connection.
    type Stream: AsyncRead + AsyncWrite + Send + Unpin + 'static;

    /// The next connection and the address of its peer.
    ///
    /// # Errors
    ///
    /// The [`io::Error`] of a failed accept, after which the door pauses (API-2.12).
    fn accept(&self) -> impl Future<Output = io::Result<(Self::Stream, SocketAddr)>> + Send;
}

impl Listener for TcpListener {
    type Stream = ClientStream;

    async fn accept(&self) -> io::Result<(ClientStream, SocketAddr)> {
        let (stream, peer) = TcpListener::accept(self).await?;
        Ok((ClientStream::new(stream), peer))
    }
}

/// What the door does with its open connections (ADM-10.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Phase {
    /// It serves them.
    Serving,
    /// It ends each one once its requests in progress are answered.
    Finishing,
    /// It closes them.
    Closing,
}

/// The phase of the door, as each connection reads it.
#[derive(Clone)]
pub(crate) struct Phases(watch::Receiver<Phase>);

impl Phases {
    /// Ends once the door reached `phase`. The end of the door is the end of every phase.
    pub(crate) async fn reached(&self, phase: Phase) {
        let _ = self.0.clone().wait_for(|current| *current >= phase).await;
    }
}

/// Serves the connections of `listener`, at most `maximum` at once, until `stop` ends; then
/// closes `listener`, gives the open connections up to `grace` to end, and closes the rest
/// (ADM-10.3). `serve` serves one connection and follows the phases it is given. It returns
/// when no connection is open.
pub(crate) async fn serve_connections<L, F, S>(
    listener: L,
    maximum: u32,
    serve: F,
    stop: impl Future<Output = ()>,
    grace: Duration,
) where
    L: Listener + Sync,
    F: Fn(L::Stream, SocketAddr, Phases) -> S + Send,
    S: Future<Output = ()> + Send + 'static,
{
    let open = Arc::new(Semaphore::new(maximum as usize));
    let (phase, phases) = watch::channel(Phase::Serving);
    let phases = Phases(phases);
    let accepting = accept_connections(&listener, &open, move |stream, peer| {
        serve(stream, peer, phases.clone())
    });
    first_of(stop, accepting).await;
    drop(listener);
    phase.send_replace(Phase::Finishing);
    // Every place of the count is free once no connection is open.
    let ended = tokio::time::timeout(grace, open.acquire_many(maximum)).await;
    if ended.is_err() {
        phase.send_replace(Phase::Closing);
        let _ = open.acquire_many(maximum).await;
    }
}

/// Accepts the connections of `listener` and serves each one in its own task with `serve`.
///
/// While no place of `open` is free, it accepts none until a connection closes. A failure to
/// accept does not stop it: it accepts again after [`ACCEPT_PAUSE`]. It returns only if its
/// count of open connections is closed, which never happens.
async fn accept_connections<L, F, S>(listener: &L, open: &Arc<Semaphore>, serve: F)
where
    L: Listener + Sync,
    F: Fn(L::Stream, SocketAddr) -> S + Send,
    S: Future<Output = ()> + Send + 'static,
{
    loop {
        let Ok(place) = Arc::clone(open).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, peer)) => {
                let connection = serve(stream, peer);
                tokio::spawn(async move {
                    connection.await;
                    drop(place);
                });
            }
            Err(_) => tokio::time::sleep(ACCEPT_PAUSE).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
    use tokio::sync::{Mutex, mpsc};
    use tokio::time::sleep;

    /// A listener that accepts what its test sends it.
    struct Queued(Mutex<mpsc::UnboundedReceiver<io::Result<DuplexStream>>>);

    impl Listener for Queued {
        type Stream = DuplexStream;

        async fn accept(&self) -> io::Result<(DuplexStream, SocketAddr)> {
            let next = self.0.lock().await.recv().await;
            let stream = next.unwrap_or_else(|| Err(io::ErrorKind::NotConnected.into()))?;
            Ok((stream, "192.0.2.1:4000".parse().unwrap()))
        }
    }

    /// The door of the test: it echoes what each connection sends, until the connection closes,
    /// and counts the connections it accepted.
    struct Door {
        connections: mpsc::UnboundedSender<io::Result<DuplexStream>>,
        accepted: Arc<AtomicUsize>,
    }

    impl Door {
        fn open(maximum: u32) -> Self {
            let (connections, queue) = mpsc::unbounded_channel();
            let accepted = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&accepted);
            tokio::spawn(async move {
                let listener = Queued(Mutex::new(queue));
                let open = Arc::new(Semaphore::new(maximum as usize));
                accept_connections(&listener, &open, |mut stream, _| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    async move {
                        let mut buffer = [0_u8; 64];
                        while let Ok(read @ 1..) = stream.read(&mut buffer).await {
                            let _ = stream.write_all(&buffer[..read]).await;
                        }
                    }
                })
                .await;
            });
            Self {
                connections,
                accepted,
            }
        }

        /// A new connection, as its client sees it.
        fn connect(&self) -> DuplexStream {
            let (client, server) = duplex(64);
            self.connections.send(Ok(server)).unwrap();
            client
        }

        fn fail_to_accept(&self) {
            self.connections
                .send(Err(io::ErrorKind::OutOfMemory.into()))
                .unwrap();
        }

        fn accepted(&self) -> usize {
            self.accepted.load(Ordering::SeqCst)
        }
    }

    async fn answers(client: &mut DuplexStream) -> bool {
        client.write_all(b"ping").await.unwrap();
        let mut echo = [0_u8; 4];
        client.read_exact(&mut echo).await.is_ok() && &echo == b"ping"
    }

    fn paused() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
    }

    #[test]
    fn api_2_12_the_next_connection_waits_until_one_of_4096_closes() {
        paused().block_on(async {
            let door = Door::open(MAXIMUM_CONNECTIONS);
            let maximum = MAXIMUM_CONNECTIONS as usize;
            let mut clients: Vec<_> = (0..maximum).map(|_| door.connect()).collect();
            let mut waiting = door.connect();
            sleep(Duration::from_secs(1)).await;
            assert_eq!(door.accepted(), maximum);
            assert!(answers(&mut clients[0]).await);
            assert!(answers(&mut clients[maximum - 1]).await);
            sleep(Duration::from_secs(60)).await;
            assert_eq!(door.accepted(), maximum);
            drop(clients.swap_remove(7));
            assert!(answers(&mut waiting).await);
            assert_eq!(door.accepted(), maximum + 1);
            assert!(answers(&mut clients[7]).await);
        });
    }

    /// Serves two connections, one that ends when the door finishes and one that never does,
    /// stops after a second and returns when the door ended.
    #[test]
    fn adm_10_3_a_stop_waits_for_the_connections_then_closes_the_rest() {
        paused().block_on(async {
            let (connections, queue) = mpsc::unbounded_channel();
            let listener = Queued(Mutex::new(queue));
            let mut clients = Vec::new();
            for _ in 0..2 {
                let (client, server) = duplex(64);
                connections.send(Ok(server)).unwrap();
                clients.push(client);
            }
            let served = AtomicUsize::new(0);
            let serve = |stream: DuplexStream, _, phases: Phases| {
                let last = served.fetch_add(1, Ordering::SeqCst) == 1;
                async move {
                    let phase = if last {
                        Phase::Closing
                    } else {
                        Phase::Finishing
                    };
                    phases.reached(phase).await;
                    drop(stream);
                }
            };
            let stop = sleep(Duration::from_secs(1));
            let grace = Duration::from_secs(20);
            let mut serving = std::pin::pin!(serve_connections(listener, 8, serve, stop, grace));
            let before = tokio::time::timeout(Duration::from_millis(20_900), serving.as_mut());
            assert!(before.await.is_err());
            let after = tokio::time::timeout(Duration::from_millis(200), serving);
            assert!(after.await.is_ok());
            assert_eq!(served.load(Ordering::SeqCst), 2);
            let mut rest = Vec::new();
            for client in &mut clients {
                assert!(matches!(client.read_to_end(&mut rest).await, Ok(0)));
            }
            assert!(connections.send(Err(io::ErrorKind::Other.into())).is_err());
        });
    }

    #[test]
    fn api_2_12_a_failure_to_accept_pauses_100_milliseconds_and_the_door_keeps_serving() {
        paused().block_on(async {
            let door = Door::open(MAXIMUM_CONNECTIONS);
            let mut first = door.connect();
            door.fail_to_accept();
            let mut second = door.connect();
            sleep(Duration::from_millis(99)).await;
            assert_eq!(door.accepted(), 1);
            assert!(answers(&mut first).await);
            sleep(Duration::from_millis(2)).await;
            assert_eq!(door.accepted(), 2);
            assert!(answers(&mut second).await);
            assert!(answers(&mut first).await);
        });
    }
}
