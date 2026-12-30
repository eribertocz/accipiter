//! LIM-7: the clients that do not take their result in time, over real worker processes, the real
//! door, real connections and real spools on disk.

#![cfg(test)]

mod cache_support;
mod common;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use accipiter_core::ClientLimits;
use accipiter_limits::LimitsSettings;
use accipiter_ports::ByteSize;
use common::installation::Installation;
use common::served::{Served, Stopwatch};
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::{Fixture, ISOLATION, Published, Relation};
use isolation_support::{Clients, Replica};
use lanes_support::{Watch, replica_for, settings};
use tokio::net::TcpSocket;

/// Pages whose text is as much as the test asks, from little data.
const PAGES: Fixture = Fixture {
    name: "pages",
    relations: &[
        Relation {
            name: "public.pages",
            columns: &[("page_id", "INTEGER"), ("document_id", "INTEGER")],
            published: Published::Pinned,
        },
        Relation {
            name: "public.documents",
            columns: &[("document_id", "INTEGER"), ("body", "VARCHAR")],
            published: Published::Pinned,
        },
    ],
    ..ISOLATION
};

/// The letters of the text of a page.
const LETTERS: u32 = 4096;

/// About 60 MB of text: more than the margin of the door and what the system keeps of a
/// connection.
const MANY_PAGES: u32 = 15_000;

/// The longest wait for what must happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// Held by each test with a replica in this process, whose memory one of them measures.
static ALONE: Mutex<()> = Mutex::new(());

/// The lane `screen` with one worker process, for results of up to 4 GB.
fn wide() -> LimitsSettings {
    let mut settings = settings(&["screen"], PATIENCE);
    let limits = &mut settings.lanes[0].1.limits;
    limits.timeout = PATIENCE;
    limits.max_rows = 1 << 21;
    limits.max_result_bytes = ByteSize::new(4 << 30);
    limits.worker_memory = ByteSize::new(1 << 30);
    limits.worker_temp = ByteSize::new(4 << 30);
    settings.defaults = *limits;
    settings
}

/// The replica of the test `test` over [`PAGES`], and its watch.
fn replica(test: &str, clients: Clients) -> Option<(Replica, Arc<Watch>)> {
    replica_for(test, &wide(), &PAGES, clients)
}

/// The question for the text of the first `pages` pages.
fn text_of(pages: u32) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"dimensions": ["pages.page_id", "documents.body"],
                       "metrics": ["page_count"], "filter": "pages.page_id < {pages}"}},
            "result_format": "arrow"}}"#
    )
}

/// The answer to a small question, which waits for the one worker process to be free.
fn small(replica: &Replica, pages: u32) -> Answer {
    let token = &replica.profile("reader-south").token;
    let body = text_of(pages);
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// A client that asked for the text of many pages, and reads what the test tells it to.
struct Client {
    stream: TcpStream,
    request_id: String,
    token: String,
}

impl Client {
    /// Asks `replica` for `pages` pages and reads the headers of the answer. Its system keeps
    /// little of what it does not read, as that of a client far away.
    fn ask(replica: &Replica, pages: u32) -> Self {
        let token = replica.profile("reader-north").token.clone();
        let mut stream = connect(replica.address);
        let body = text_of(pages);
        let head = format!(
            "POST /v1/query HTTP/1.1\r\nHost: a.test.example\r\nAuthorization: Bearer {token}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0_u8];
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap().to_lowercase();
        assert!(head.starts_with("http/1.1 200"), "{head}");
        let request_id = head
            .lines()
            .find_map(|line| line.strip_prefix("accipiter-request-id: "));
        let request_id = request_id.unwrap().to_owned();
        Self {
            stream,
            request_id,
            token,
        }
    }

    /// Reads `bytes` more.
    fn read(&mut self, bytes: usize) -> std::io::Result<()> {
        self.stream.read_exact(&mut vec![0_u8; bytes])
    }

    /// The bytes until the connection ends, and whether the answer ended as it must.
    fn read_to_the_end(&mut self) -> (usize, bool) {
        let mut buffer = vec![0_u8; 1 << 16];
        let (mut read, mut last) = (0, Vec::new());
        while let Ok(more @ 1..) = self.stream.read(&mut buffer) {
            read += more;
            last.extend_from_slice(&buffer[..more]);
            last.drain(..last.len().saturating_sub(5));
            if last == b"0\r\n\r\n" {
                return (read, true);
            }
        }
        (read, false)
    }

    /// The status of its request.
    fn status(&self, replica: &Replica) -> serde_json::Value {
        let path = format!("/v1/requests/{}", self.request_id);
        let answer = replica.send(&Call::new("GET", &path, Some(&self.token)));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()
    }

    /// Waits until its request ends, and gives its status.
    fn ended(&self, replica: &Replica) -> serde_json::Value {
        let since = Stopwatch::start();
        loop {
            let status = self.status(replica);
            if status["status"] != "running" {
                return status;
            }
            assert!(since.elapsed() < PATIENCE, "it does not end: {status}");
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A connection to `address` whose client keeps at most a few KB that it did not read.
fn connect(address: SocketAddr) -> TcpStream {
    session_pin_support::block_on(async {
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(4096).unwrap();
        let stream = socket.connect(address).await.unwrap().into_std().unwrap();
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream
    })
}

/// The resident memory of this process, which is the main process of the replica, in bytes.
#[cfg(target_os = "linux")]
fn resident() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kilobytes = line.unwrap().trim().trim_end_matches(" kB");
    kilobytes.parse::<u64>().unwrap() * 1024
}

/// The most resident memory of this process until `work` ends.
#[cfg(target_os = "linux")]
fn most_resident(work: impl FnOnce()) -> u64 {
    use std::sync::atomic::{AtomicBool, Ordering};

    let ended = AtomicBool::new(false);
    thread::scope(|scope| {
        let watching = scope.spawn(|| {
            let mut most = 0;
            while !ended.load(Ordering::SeqCst) {
                most = resident().max(most);
                thread::sleep(Duration::from_millis(20));
            }
            most
        });
        work();
        ended.store(true, Ordering::SeqCst);
        watching.join().unwrap()
    })
}

// Covers: behavior/limits/lanes-and-fairness.md#12
#[cfg(target_os = "linux")]
#[test]
fn lim_7_1_a_client_at_1_kb_a_second_holds_neither_the_worker_nor_the_memory() {
    /// The margin of the door, the batches in flight and what the allocator keeps, far from the
    /// 1 GiB of the result.
    const CONSTANT: u64 = 64 << 20;
    /// 1 GiB of text.
    const EVERY_PAGE: u32 = 1 << 18;

    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let clients = Clients {
        limits: ClientLimits {
            slow_client_idle: Duration::from_secs(10),
            ..ClientLimits::default()
        },
        spool_bytes: 4 << 30,
        ..Clients::default()
    };
    let Some((replica, _)) = replica("slow-memory", clients) else {
        return;
    };
    assert_eq!(small(&replica, 1).status, 200);
    let before = resident();
    let mut client = None;
    let most = most_resident(|| {
        let mut slow = Client::ask(&replica, EVERY_PAGE);
        let read_slowly = |slow: &mut Client, seconds: u32| {
            for _ in 0..seconds {
                slow.read(1000).unwrap();
                thread::sleep(Duration::from_secs(1));
            }
        };
        thread::scope(|scope| {
            // The one worker process answers another as soon as the query ends.
            let other = scope.spawn(|| small(&replica, 2).status);
            while !other.is_finished() {
                read_slowly(&mut slow, 1);
            }
            assert_eq!(other.join().unwrap(), 200);
        });
        // More than the time a client may take nothing: this one takes a little.
        read_slowly(&mut slow, 14);
        client = Some(slow);
    });
    let client = client.unwrap();
    let status = client.status(&replica);
    assert_eq!(status["status"], "running", "{status}");
    let spools = replica.spools();
    assert_eq!(spools.len(), 1);
    assert!(std::fs::metadata(&spools[0]).unwrap().len() > 1_000_000_000);
    let grown = most.saturating_sub(before);
    assert!(grown < CONSTANT, "{} MiB more", grown >> 20);
    drop(client);
    let since = Stopwatch::start();
    while !replica.spools().is_empty() {
        assert!(since.elapsed() < PATIENCE, "the spool is still there");
        thread::sleep(Duration::from_millis(20));
    }
}

// Covers: behavior/limits/lanes-and-fairness.md#13
#[test]
fn lim_7_3_a_client_that_stops_reading_is_cancelled_and_its_spool_deleted() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let clients = Clients {
        limits: ClientLimits {
            slow_client_idle: Duration::from_secs(5),
            ..ClientLimits::default()
        },
        ..Clients::default()
    };
    let Some((replica, _)) = replica("slow-stopped", clients) else {
        return;
    };
    let mut client = Client::ask(&replica, MANY_PAGES);
    assert_eq!(small(&replica, 1).status, 200, "the worker process is free");
    assert_eq!(replica.spools().len(), 1);
    let status = client.ended(&replica);
    assert_eq!(status["status"], "cancelled", "{status}");
    assert_eq!(status["error"]["code"], "ACC_LIM_SLOW_CLIENT", "{status}");
    assert_eq!(replica.spools(), Vec::<PathBuf>::new());
    let (_, whole) = client.read_to_the_end();
    assert!(!whole, "the answer is cut");
}

// Covers: behavior/limits/lanes-and-fairness.md#27
#[test]
fn lim_7_2a_a_spool_without_room_ends_the_request_and_frees_the_worker() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let clients = Clients {
        spool_bytes: 8 << 20,
        ..Clients::default()
    };
    let Some((replica, _)) = replica("slow-full", clients) else {
        return;
    };
    let mut client = Client::ask(&replica, 2 * MANY_PAGES);
    client.read(20_000_000).unwrap();
    let status = client.ended(&replica);
    assert_eq!(status["status"], "failed", "{status}");
    assert_eq!(status["error"]["code"], "ACC_OPS_STORAGE_FULL", "{status}");
    let (_, whole) = client.read_to_the_end();
    assert!(!whole, "the answer is cut");
    assert_eq!(small(&replica, 1).status, 200, "the worker process is free");
    assert_eq!(replica.spools(), Vec::<PathBuf>::new());
}

#[test]
fn lim_7_1_a_client_that_keeps_up_gets_everything_and_nothing_is_written() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let clients = Clients {
        // Whatever the computer takes, no pause of this client is out of time.
        limits: ClientLimits {
            grace: Duration::from_hours(1),
            ..ClientLimits::default()
        },
        // The first part of a spool would not fit.
        spool_bytes: 1,
        ..Clients::default()
    };
    let Some((replica, _)) = replica("slow-none", clients) else {
        return;
    };
    let answer = small(&replica, MANY_PAGES);
    assert_eq!(answer.status, 200);
    assert!(answer.body.len() > (MANY_PAGES * LETTERS) as usize);
}

// Covers: behavior/limits/lanes-and-fairness.md#26
#[test]
fn lim_7_2a_the_spools_of_a_killed_replica_are_gone_once_another_starts() {
    let installation = Installation::new("slow-killed");
    let spools = installation.root().join("local/spool");
    let directories = || -> Vec<_> {
        let entries = std::fs::read_dir(&spools).expect("the directory of the spools exists");
        entries.map(|entry| entry.unwrap().path()).collect()
    };
    let first = Served::start(&installation);
    let [killed] = directories().try_into().unwrap();
    std::fs::write(killed.join("0123"), b"encrypted").unwrap();
    // Dropped while it runs, it is killed.
    drop(first);
    assert!(killed.join("0123").exists());
    let second = Served::start(&installation);
    assert!(!killed.join("0123").exists());
    assert_eq!(directories().len(), 1);
    assert_eq!(second.stop().status, Some(0));
    assert_eq!(directories(), Vec::<PathBuf>::new());
}
