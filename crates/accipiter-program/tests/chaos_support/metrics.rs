//! The place where the metrics of a replica arrive (OPS-5.1): what it was sent, as bytes, in which
//! the type of an alarm can be found.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use super::until;

/// The exports received so far.
pub struct Metrics {
    /// The address of the place, for `telemetry.otlp_endpoint`.
    pub address: String,
    received: Arc<Mutex<Vec<u8>>>,
}

impl Metrics {
    /// Listens on a free port until the test program ends.
    pub fn listen() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&received);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let kept = Arc::clone(&kept);
                std::thread::spawn(move || receive(stream, &kept));
            }
        });
        Self { address, received }
    }

    /// Waits until an alarm of the type `alarm` arrives (OPS-5.7), from a replica that was stopped:
    /// it sends what it counted when it stops, and every minute until then.
    pub fn until_alarm(&self, alarm: &str) {
        until(alarm, || {
            let received = self.received.lock().unwrap();
            let holds = |text: &str| {
                let text = text.as_bytes();
                received.windows(text.len()).any(|window| window == text)
            };
            holds("accipiter_alarms_total") && holds(alarm)
        });
    }
}

/// Keeps every byte of `stream`, whose requests are answered one after another.
fn receive(mut stream: TcpStream, kept: &Mutex<Vec<u8>>) {
    let mut request = Vec::new();
    let mut buffer = [0_u8; 16 * 1024];
    while let Ok(read @ 1..) = stream.read(&mut buffer) {
        request.extend_from_slice(&buffer[..read]);
        if !is_whole(&request) {
            continue;
        }
        kept.lock().unwrap().append(&mut request);
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        if stream.write_all(answer).is_err() {
            return;
        }
    }
}

/// Whether `request` holds its headers and as many bytes of its body as they state.
fn is_whole(request: &[u8]) -> bool {
    let Some(end) = request.windows(4).position(|four| four == b"\r\n\r\n") else {
        return false;
    };
    let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
    let length = headers
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    request.len() >= end + 4 + length
}
