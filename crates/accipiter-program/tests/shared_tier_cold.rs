//! A store that is slow only until it is connected (CCH-3.5, CCH-3.5a): the reads that gave up
//! leave a connection for those that follow. The store is a server of this test that answers as
//! S3 does, and that serves a connection only once the test lets it, as if its handshake lasted
//! until then: no time is compared with another.

#![cfg(test)]

mod shared_tier;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_ports::{Clock as _, SystemClock};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, S3Endpoint,
    StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use shared_tier::{Installation, Replica, found, store};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;

/// How long the replica waits for an answer, in milliseconds. The first reads wait for it whole,
/// because nothing answers them; the last one is answered, and has it for a loaded machine.
const LOOKUP: u64 = 5_000;

/// How long the replica waits for a whole entry, in milliseconds: longer than [`LOOKUP`], which is
/// the wait of this test.
const READ: u64 = 60_000;

type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// The server, as the test governs it.
struct Server {
    endpoint: String,
    objects: Objects,
    /// The connections that arrived.
    arrived: Arc<AtomicUsize>,
    /// How many of them, from the first, are served; the others are held.
    served: watch::Sender<usize>,
}

impl Server {
    fn arrived(&self) -> usize {
        self.arrived.load(Ordering::SeqCst)
    }

    /// Serves the connections that arrived until now, and holds those that arrive later.
    fn serve_arrived(&self) {
        self.served.send_replace(self.arrived());
    }
}

/// Waits until `condition` holds.
async fn until(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..6_000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("in a minute, never {what}");
}

/// Serves one connection until it closes.
async fn serve(stream: TcpStream, objects: Objects) -> Option<()> {
    let mut stream = BufReader::new(stream);
    loop {
        let mut request = String::new();
        stream.read_line(&mut request).await.ok()?;
        let mut length = 0;
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await.ok()? <= 2 {
                break;
            }
            let line = line.to_ascii_lowercase();
            if let Some(value) = line.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.ok()?;
        let mut words = request.split(' ');
        let (method, path) = (words.next()?, words.next()?);
        // The connection that opened the place ends there, so that the reads begin without one.
        let listing = path.contains("list-type");
        let (status, content) = match method {
            "PUT" => {
                objects.lock().unwrap().insert(path.to_owned(), body);
                ("200 OK", Vec::new())
            }
            "GET" if listing => {
                let empty = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
                ("200 OK", empty.into())
            }
            _ => match objects.lock().unwrap().get(path) {
                Some(object) => ("200 OK", object.clone()),
                None => ("404 Not Found", Vec::new()),
            },
        };
        let connection = if listing { "close" } else { "keep-alive" };
        let length = content.len();
        let head = format!(
            "HTTP/1.1 {status}\r\nconnection: {connection}\r\ncontent-length: {length}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await.ok()?;
        stream.write_all(&content).await.ok()?;
        if listing {
            return Some(());
        }
    }
}

/// A server with no object, which serves every connection until the test says otherwise.
async fn server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server {
        endpoint: format!("http://{address}"),
        objects: Objects::default(),
        arrived: Arc::default(),
        served: watch::Sender::new(usize::MAX),
    };
    let (objects, arrived) = (Arc::clone(&server.objects), Arc::clone(&server.arrived));
    let limit = server.served.subscribe();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let number = arrived.fetch_add(1, Ordering::SeqCst);
            let (objects, mut limit) = (Arc::clone(&objects), limit.clone());
            tokio::spawn(async move {
                if limit.wait_for(|served| number < *served).await.is_ok() {
                    serve(stream, objects).await;
                }
            });
        }
    });
    server
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

fn new_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// The places of one replica, with connections of its own to the server at `endpoint`.
async fn open_replica(name: &str, endpoint: &str) -> &'static Places {
    let root = format!("accipiter-shared-cold-{}-{name}", std::process::id());
    let root = std::env::temp_dir().join(root);
    let secrets = new_directory(&root, "secrets");
    let credentials = secrets.join("storage");
    fs::write(&credentials, "invented-key-id\ninvented-secret\n").unwrap();
    restrict(&credentials, 0o600);
    let max_bytes = MaxBytes::new(1 << 20).unwrap();
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(&root, name),
        },
        max_bytes,
    };
    let transport = Transport::DevelopmentAllowsHttp;
    let declaration = StorageDeclaration {
        s3: Some(S3Endpoint::new(endpoint, "us-east-1", true, transport).unwrap()),
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new("work").unwrap(),
                credentials: SecretReference::named("storage").unwrap(),
            },
            max_bytes,
        },
        local_temporary: LocalDeclaration {
            path: new_directory(&root, "local_temp"),
            max_bytes,
        },
        seals_copy: None,
    };
    let secrets = SecretReader::open(secrets).unwrap();
    let clock = Arc::new(SystemClock::new());
    let places = Places::open(&declaration, &secrets, clock).await.unwrap();
    Box::leak(Box::new(places))
}

#[test]
fn cch_3_5a_a_store_that_is_slow_only_to_connect_is_asked_again_after_the_pause() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(async {
        let server = server().await;
        let writer = open_replica("writer", &server.endpoint).await;
        let reader = open_replica("reader", &server.endpoint).await;
        let now = SystemClock::new().now_utc();
        let installation = Installation::over(&[writer, reader], now).await;
        store(&installation.replica(Replica::number(0)), "abc", 1_000);
        let written = || !server.objects.lock().unwrap().is_empty();
        until("the entry was written", written).await;
        let replica = installation.replica(Replica {
            lookup: LOOKUP,
            read: READ,
            ..Replica::number(1)
        });
        // Every connection from here on is held.
        let before = server.arrived();
        server.serve_arrived();
        let mut reads = JoinSet::new();
        for number in 0..6 {
            let replica = Arc::clone(&replica);
            reads.spawn(async move { found(&replica, &format!("k{number}")).await });
        }
        assert_eq!(reads.join_all().await, [None; 6]);
        let tier = replica.shared().unwrap();
        assert!(!tier.is_available());
        let answered = || installation.stores[1].answered.load(Ordering::SeqCst);
        assert_eq!(answered(), 0, "all of them gave up");
        until("the six arrived", || server.arrived() >= before + 6).await;
        server.serve_arrived();
        until("the opening that was left ended", || answered() == 1).await;
        // A new connection would be held: only the one that was left can answer.
        installation.clock.advance(Duration::from_secs(30));
        assert_eq!(found(&replica, "abc").await, Some(1_000));
        assert!(tier.is_available());
    });
}
