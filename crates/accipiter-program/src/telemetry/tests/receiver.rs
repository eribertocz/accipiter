//! A local OTLP receiver for the tests: it records every request, and answers 200 or never.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One request the receiver read.
#[derive(Clone, Debug)]
pub struct Received {
    /// The path.
    pub path: String,
    /// The value of `Content-Type`.
    pub content_type: String,
    /// The body.
    pub body: Vec<u8>,
}

/// How the receiver behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behavior {
    /// It answers every request with 200.
    Answering,
    /// It accepts connections and never answers.
    Hanging,
}

/// A receiver listening on an ephemeral loopback port.
pub struct Receiver {
    /// The endpoint, `http://127.0.0.1:<port>`.
    pub endpoint: String,
    received: Arc<Mutex<Vec<Received>>>,
}

fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split_whitespace().nth(1)?.to_owned();
    let (mut length, mut content_type) = (0, String::new());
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
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Received {
        path,
        content_type,
        body,
    })
}

fn serve(mut stream: TcpStream, behavior: Behavior, received: &Mutex<Vec<Received>>) {
    while let Some(request) = read_request(&stream) {
        received.lock().unwrap().push(request);
        if behavior == Behavior::Hanging {
            std::thread::sleep(Duration::from_secs(3600));
        }
        let answer =
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-protobuf\r\nContent-Length: 0\r\n\r\n";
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
        let received = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&received);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || serve(stream, behavior, &shared));
            }
        });
        Self { endpoint, received }
    }

    /// Every request read so far.
    pub fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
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
