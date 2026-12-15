//! Accepting connections: at most [`MAXIMUM_CONNECTIONS`] open at once, and a pause after a
//! failure to accept (API-2.12).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

/// The largest number of connections the door holds open at once (API-2.12) **[Default]**.
pub(crate) const MAXIMUM_CONNECTIONS: usize = 4096;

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
    type Stream = TcpStream;

    fn accept(&self) -> impl Future<Output = io::Result<(TcpStream, SocketAddr)>> + Send {
        TcpListener::accept(self)
    }
}

/// Accepts the connections of `listener` and serves each one in its own task with `serve`.
///
/// While `maximum` connections are open, it accepts none until one of them closes. A failure to
/// accept does not stop it: it accepts again after [`ACCEPT_PAUSE`]. It returns only if its
/// count of open connections is closed, which never happens.
pub(crate) async fn accept_connections<L, F, S>(listener: &L, maximum: usize, serve: F)
where
    L: Listener + Sync,
    F: Fn(L::Stream, SocketAddr) -> S + Send,
    S: Future<Output = ()> + Send + 'static,
{
    let open = Arc::new(Semaphore::new(maximum));
    loop {
        let Ok(place) = Arc::clone(&open).acquire_owned().await else {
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
        fn open(maximum: usize) -> Self {
            let (connections, queue) = mpsc::unbounded_channel();
            let accepted = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&accepted);
            tokio::spawn(async move {
                let listener = Queued(Mutex::new(queue));
                accept_connections(&listener, maximum, |mut stream, _| {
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
            let mut clients: Vec<_> = (0..MAXIMUM_CONNECTIONS).map(|_| door.connect()).collect();
            let mut waiting = door.connect();
            sleep(Duration::from_secs(1)).await;
            assert_eq!(door.accepted(), MAXIMUM_CONNECTIONS);
            assert!(answers(&mut clients[0]).await);
            assert!(answers(&mut clients[MAXIMUM_CONNECTIONS - 1]).await);
            sleep(Duration::from_secs(60)).await;
            assert_eq!(door.accepted(), MAXIMUM_CONNECTIONS);
            drop(clients.swap_remove(7));
            assert!(answers(&mut waiting).await);
            assert_eq!(door.accepted(), MAXIMUM_CONNECTIONS + 1);
            assert!(answers(&mut clients[7]).await);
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
