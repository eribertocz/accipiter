//! The door over connections in memory, in a runtime whose clock is paused: it advances only when
//! every task waits, so a time limit of the door passes at once.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{ClientLimits, TestClock};
use accipiter_door_mcp::start;
use accipiter_http::Listener;
use tokio::io::{DuplexStream, duplex};
use tokio::sync::{Mutex, mpsc};

use super::{Data, path, settings};

/// A current-thread runtime with I/O and a paused clock.
pub fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
}

/// The connections that a client opens to the door.
struct Connections(Mutex<mpsc::UnboundedReceiver<DuplexStream>>);

impl Listener for Connections {
    type Stream = DuplexStream;

    async fn accept(&self) -> io::Result<(DuplexStream, SocketAddr)> {
        match self.0.lock().await.recv().await {
            Some(stream) => Ok((stream, "192.0.2.7:40000".parse().unwrap())),
            None => std::future::pending().await,
        }
    }
}

/// A door that serves in-memory connections, in the current runtime.
pub struct Door {
    connections: mpsc::UnboundedSender<DuplexStream>,
    pub clock: Arc<TestClock>,
    pub data: Data,
}

impl Door {
    /// Starts a door whose clients take at most `limits`.
    pub async fn open(limits: ClientLimits) -> Self {
        let (path, data, clock) = path(limits);
        let door = start(settings(), Arc::clone(&path)).await.unwrap();
        let (connections, accepted) = mpsc::unbounded_channel();
        tokio::spawn(door.serve_from(Connections(Mutex::new(accepted))));
        Self {
            connections,
            clock,
            data,
        }
    }

    /// Lets `seconds` pass, one at a time, for the clock of the replica and that of the runtime.
    /// The paused clock does not advance by itself while a thread runs a query, so it is moved here,
    /// and every task then runs until it waits again.
    pub async fn pass(&self, seconds: u64) {
        for _ in 0..seconds {
            self.clock.advance(Duration::from_secs(1));
            tokio::time::advance(Duration::from_secs(1)).await;
            for _ in 0..10 {
                std::thread::sleep(Duration::from_micros(200));
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
            }
        }
    }

    /// The client side of a new connection.
    pub fn connect(&self) -> DuplexStream {
        let (client, server) = duplex(64 * 1024);
        self.connections.send(server).unwrap();
        client
    }
}

/// The client side of a new connection to a new door, which serves in the current runtime.
pub async fn connect() -> DuplexStream {
    Door::open(ClientLimits::default()).await.connect()
}
