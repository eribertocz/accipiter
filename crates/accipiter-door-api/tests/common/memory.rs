//! A door that serves in-memory connections, in a runtime whose clock is paused: the clock
//! advances only when every task waits, and with no byte in flight outside the runtime, a task
//! that waits has nothing left to read.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_core::{ClientLimits, QueryPath, TestClock};
use accipiter_door_api::{DoorSwitch, start};
use accipiter_http::Listener;
use tokio::io::{DuplexStream, duplex};
use tokio::sync::{Mutex, mpsc};

use super::{Data, Mode, Recorded, request_path_with, settings};

/// A current-thread runtime with I/O and a paused clock, which advances whenever every task
/// waits.
pub fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
}

/// The in-memory connections a test opens to its door.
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
    pub events: Arc<Recorded>,
    pub clock: Arc<TestClock>,
    pub data: Data,
}

impl Door {
    /// Starts a door in `mode`.
    pub async fn open(mode: Mode) -> Self {
        Self::open_within(mode, ClientLimits::default()).await
    }

    /// Starts a door in `mode` whose clients take at most `limits`.
    pub async fn open_within(mode: Mode, limits: ClientLimits) -> Self {
        let (path, clock, events) = request_path_with(None);
        let (components, data) = Data::new(clock.clone());
        let path = QueryPath::new(path, components).with_client_limits(limits);
        let path = Arc::new(path.with_cache_administration(data.cache.clone()));
        let switch = DoorSwitch::On(Box::new(settings(mode, "127.0.0.1:0".parse().unwrap())));
        let door = start(switch, path).await.unwrap().unwrap();
        let (connections, accepted) = mpsc::unbounded_channel();
        tokio::spawn(door.serve_from(Connections(Mutex::new(accepted))));
        Self {
            connections,
            events,
            clock,
            data,
        }
    }

    /// Lets `duration` pass, a second at a time, for the clock of the replica and that of the
    /// runtime.
    pub async fn pass(&self, duration: std::time::Duration) {
        let second = std::time::Duration::from_secs(1);
        for _ in 0..duration.as_secs() {
            self.clock.advance(second);
            tokio::time::sleep(second).await;
        }
    }

    /// A new connection, as its client sees it.
    pub fn connect(&self) -> DuplexStream {
        let (client, server) = duplex(64 * 1024);
        self.connections.send(server).unwrap();
        client
    }
}
