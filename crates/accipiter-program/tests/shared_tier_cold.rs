//! A store that is slow only until it is connected (CCH-3.5, CCH-3.5a): the reads that gave up
//! leave a connection for those that follow. The store is a server of this test that answers as
//! S3 does, and that begins to serve each connection late, as a handshake far away does.

#![cfg(test)]

mod shared_tier;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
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
use tokio::task::JoinSet;

/// How long the server takes to begin to serve a connection.
const HANDSHAKE: Duration = Duration::from_millis(900);

/// How long the replica waits for an answer, in milliseconds.
const LOOKUP: u64 = 300;

type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// Serves one connection, late.
async fn serve(stream: TcpStream, objects: Objects) -> Option<()> {
    tokio::time::sleep(HANDSHAKE).await;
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

/// The address of a server with no object.
async fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let objects = Objects::default();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, Arc::clone(&objects)));
        }
    });
    format!("http://{address}")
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
        let endpoint = server().await;
        let writer = open_replica("writer", &endpoint).await;
        let reader = open_replica("reader", &endpoint).await;
        let now = SystemClock::new().now_utc();
        let installation = Installation::over(&[writer, reader], now).await;
        store(&installation.replica(Replica::number(0)), "abc", 1_000);
        let replica = installation.replica(Replica {
            lookup: LOOKUP,
            ..Replica::number(1)
        });
        let mut reads = JoinSet::new();
        for number in 0..6 {
            let replica = Arc::clone(&replica);
            reads.spawn(async move { found(&replica, &format!("k{number}")).await });
        }
        assert_eq!(reads.join_all().await, [None; 6]);
        tokio::time::sleep(HANDSHAKE * 2).await;
        let tier = replica.shared().unwrap();
        for _ in 0..2 {
            installation.clock.advance(Duration::from_secs(30));
            if found(&replica, "abc").await.is_some() {
                break;
            }
            tokio::time::sleep(HANDSHAKE * 2).await;
        }
        assert!(tier.is_available());
        replica.clear();
        assert_eq!(found(&replica, "abc").await, Some(1_000));
    });
}
