//! The door over connections in memory, in a runtime whose clock is paused: it advances only when
//! every task waits, so a time limit of the door passes at once.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_core::ClientLimits;
use accipiter_door_mcp::start;
use accipiter_http::Listener;
use tokio::io::{DuplexStream, duplex};
use tokio::sync::{Mutex, mpsc};

use super::{path, settings};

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

/// The client side of a new connection to a new door, which serves in the current runtime.
pub async fn connect() -> DuplexStream {
    let (path, _) = path(ClientLimits::default());
    let door = start(settings(), Arc::clone(&path)).await.unwrap();
    let (connections, accepted) = mpsc::unbounded_channel();
    tokio::spawn(door.serve_from(Connections(Mutex::new(accepted))));
    let (client, server) = duplex(64 * 1024);
    connections.send(server).unwrap();
    client
}
