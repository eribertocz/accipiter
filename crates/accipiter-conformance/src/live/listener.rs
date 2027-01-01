//! A small HTTP/1.1 server on this machine, for the test services that the runner gives to the
//! replica: the issuers and the receiver of the telemetry.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::failure::Failure;

/// The longest wait for a byte of a request.
const PATIENCE: Duration = Duration::from_secs(10);

/// What answers a request, given as its head and its body: a JSON document.
pub type Answering = Arc<dyn Fn(&str, &[u8]) -> String + Send + Sync>;

/// A server of this machine, which can stop and start again at the same address.
pub struct Listener {
    address: SocketAddr,
    answering: Answering,
    running: Option<Running>,
}

/// The thread of a server that runs, and what tells it to end.
struct Running {
    is_ending: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Listener {
    /// Starts a server on a free port, which answers every request with `answering`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when no port is free.
    pub fn start(answering: Answering) -> Result<Self, Failure> {
        let mut listener = Self {
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            answering,
            running: None,
        };
        listener.resume()?;
        Ok(listener)
    }

    /// Its port.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// Listens, at the same address as before if it ever did.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the address is not free.
    pub fn resume(&mut self) -> Result<(), Failure> {
        if self.running.is_some() {
            return Ok(());
        }
        let failed = |error| Failure::new("start a test service", error);
        let socket = TcpListener::bind(self.address).map_err(failed)?;
        self.address = socket.local_addr().map_err(failed)?;
        let is_ending = Arc::new(AtomicBool::new(false));
        let (ending, answering) = (Arc::clone(&is_ending), Arc::clone(&self.answering));
        let thread = std::thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                if ending.load(Ordering::Acquire) {
                    return;
                }
                let answering = Arc::clone(&answering);
                std::thread::spawn(move || answer(stream, &answering));
            }
        });
        self.running = Some(Running { is_ending, thread });
        Ok(())
    }

    /// Stops listening: a connection is refused from then on.
    pub fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        running.is_ending.store(true, Ordering::Release);
        // The connection wakes the thread, which then sees that it ends. One that fails finds the
        // server already stopped, and a thread that panicked has ended too.
        let _ = TcpStream::connect(self.address);
        let _ = running.thread.join();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Reads the request of `stream` and sends its answer. A client that leaves is not a failure of
/// the server.
fn answer(mut stream: TcpStream, answering: &Answering) {
    let Some((head, body)) = request(&mut stream) else {
        return;
    };
    let text = answering(&head, &body);
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{text}",
        text.len()
    );
}

/// The head and the body of the request that arrives by `stream`.
fn request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut bytes = Vec::new();
    let mut part = [0_u8; 8192];
    loop {
        let read = stream.read(&mut part).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(part.get(..read)?);
        let end = bytes.windows(4).position(|window| window == b"\r\n\r\n");
        let Some(end) = end else {
            continue;
        };
        let head = String::from_utf8_lossy(bytes.get(..end)?).into_owned();
        let length = length(&head);
        let body = bytes.get(end + 4..)?;
        if body.len() >= length {
            return Some((head, body.get(..length)?.to_vec()));
        }
    }
}

/// The length of the body that `head` states, 0 when it states none.
fn length(head: &str) -> usize {
    let headers = head.lines().filter_map(|line| line.split_once(':'));
    let mut lengths = headers.filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    let length = lengths
        .next()
        .and_then(|(_, value)| value.trim().parse().ok());
    length.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::http::{Request, send};

    #[test]
    fn cfs_3_2_a_service_answers_refuses_while_stopped_and_answers_again() {
        let echo: Answering = Arc::new(|head, body| {
            let path = head.split(' ').nth(1).unwrap();
            format!("{path} {}", String::from_utf8_lossy(body))
        });
        let mut listener = Listener::start(echo).unwrap();
        let request = Request {
            method: "POST",
            path: "/keys".to_owned(),
            headers: Vec::new(),
            body: Some("{}".to_owned()),
        };
        let port = listener.port();
        assert_eq!(send(port, &request).unwrap().body, b"/keys {}");
        listener.stop();
        assert!(send(port, &request).is_err());
        listener.resume().unwrap();
        assert_eq!(listener.port(), port);
        assert_eq!(send(port, &request).unwrap().body, b"/keys {}");
    }
}
