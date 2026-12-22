//! A local OTLP receiver for the tests: it records every request, and answers 200, 503 or
//! never, as the test switches it. While it does not answer, it knows whether the exporter
//! still holds the exchange open.

use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often a hanging receiver looks whether the exporter still holds the exchange open.
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// How many times it looks before answering: about an hour, counted without reading the
/// system time (ENG-4.2).
const HANGING_POLLS: u32 = 3600 * 50;

/// One request the receiver read.
#[derive(Clone, Debug)]
pub struct Received {
    /// The path.
    pub path: String,
    /// The value of `Content-Type`.
    pub content_type: String,
    /// The body.
    pub body: Vec<u8>,
    /// The value of `Authorization`, if any.
    pub authorization: Option<String>,
}

/// How the receiver behaves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Behavior {
    /// It answers every request with 200.
    #[default]
    Answering,
    /// It accepts connections and answers none before an hour.
    Hanging,
    /// It answers every request with 503, and records nothing.
    Refusing,
}

/// A receiver listening on an ephemeral loopback port.
pub struct Receiver {
    /// The endpoint, `http://127.0.0.1:<port>`.
    pub endpoint: String,
    received: Arc<Mutex<Vec<Received>>>,
    behavior: Arc<Mutex<Behavior>>,
    waiting: Arc<Mutex<Vec<String>>>,
}

/// What every connection of a receiver shares.
#[derive(Clone, Default)]
struct Shared {
    received: Arc<Mutex<Vec<Received>>>,
    behavior: Arc<Mutex<Behavior>>,
    waiting: Arc<Mutex<Vec<String>>>,
}

fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split_whitespace().nth(1)?.to_owned();
    let (mut length, mut content_type, mut authorization) = (0, String::new(), None);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok()?,
            "content-type" => value.trim().clone_into(&mut content_type),
            "authorization" => authorization = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Received {
        path,
        content_type,
        body,
        authorization,
    })
}

/// Whether the peer still holds `stream` open: it has neither closed nor reset it.
fn held_open(stream: &TcpStream) -> bool {
    let mut byte = [0];
    match stream.peek(&mut byte) {
        Ok(read) => read > 0,
        Err(error) => error.kind() == ErrorKind::WouldBlock,
    }
}

/// Withholds the answer to the request on `path` for about an hour, or until the peer
/// gives the exchange up; then takes `path`, which the caller added, out of `waiting`.
fn withhold(stream: &TcpStream, path: &str, waiting: &Mutex<Vec<String>>) {
    stream.set_nonblocking(true).unwrap();
    for _ in 0..HANGING_POLLS {
        if !held_open(stream) {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    stream.set_nonblocking(false).unwrap();
    let mut waiting = waiting.lock().unwrap();
    if let Some(index) = waiting.iter().position(|held| held == path) {
        waiting.remove(index);
    }
}

fn serve(mut stream: TcpStream, shared: &Shared) {
    while let Some(request) = read_request(&stream) {
        let behavior = *shared.behavior.lock().unwrap();
        let path = request.path.clone();
        if behavior == Behavior::Hanging {
            shared.waiting.lock().unwrap().push(path.clone());
        }
        if behavior != Behavior::Refusing {
            shared.received.lock().unwrap().push(request);
        }
        if behavior == Behavior::Hanging {
            withhold(&stream, &path, &shared.waiting);
        }
        let answer = if behavior == Behavior::Refusing {
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n"
        } else {
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-protobuf\r\nContent-Length: 0\r\n\r\n"
        };
        if stream.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}

impl Receiver {
    /// Starts a receiver that behaves as `behavior`.
    pub fn start(behavior: Behavior) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let shared = Shared {
            behavior: Arc::new(Mutex::new(behavior)),
            ..Shared::default()
        };
        let Shared {
            received,
            behavior,
            waiting,
        } = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = shared.clone();
                std::thread::spawn(move || serve(stream, &shared));
            }
        });
        Self {
            endpoint,
            received,
            behavior,
            waiting,
        }
    }

    /// Makes the receiver behave as `behavior` from its next request.
    pub fn switch(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap() = behavior;
    }

    /// Every request read so far.
    pub fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    /// How many requests on `path` wait for their answer, their exchange still held open by
    /// the exporter.
    pub fn waiting_on(&self, path: &str) -> usize {
        self.waiting
            .lock()
            .unwrap()
            .iter()
            .filter(|held| *held == path)
            .count()
    }

    /// The requests read on `path`, waiting about five seconds at most for at least one.
    pub fn on(&self, path: &str) -> Vec<Received> {
        let mut found = Vec::new();
        for _ in 0..250 {
            found = self
                .received()
                .into_iter()
                .filter(|request| request.path == path)
                .collect();
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        found
    }
}
