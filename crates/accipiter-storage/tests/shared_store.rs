//! The work place as the shared tier of the cache uses it (CCH-3.2, CCH-5.4b, CCH-5.5), over a
//! local directory and, on the wire, over a server that answers as S3 does. The real server is
//! that of `object_storage.rs`.

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{
    Clock as _, ObjectKey, ObjectStore, SharedStore, StoreError, SystemClock, parse_instant,
};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, ObjectPlace, PlaceDeclaration, PlaceLocation, Places,
    S3Endpoint, StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// A new, empty directory, private to its owner.
fn directory(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("accipiter-shared-{}-{number}-{name}", std::process::id());
    let path = std::env::temp_dir().join(name);
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// Four places, with the work place at `location` and of at most `max_bytes`.
async fn places(location: PlaceLocation, s3: Option<S3Endpoint>, max_bytes: u64) -> Places {
    let secrets = directory("secrets");
    let credentials = secrets.join("work");
    fs::write(&credentials, "invented-key-id\ninvented-secret\n").unwrap();
    restrict(&credentials, 0o600);
    let max_bytes = MaxBytes::new(max_bytes).unwrap();
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: directory(name),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3,
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: PlaceDeclaration {
            location,
            max_bytes,
        },
        local_temporary: LocalDeclaration {
            path: directory("temporary"),
            max_bytes,
        },
        seals_copy: None,
    };
    let secrets = SecretReader::open(secrets).unwrap();
    Places::open(&declaration, &secrets, Arc::new(SystemClock::new()))
        .await
        .unwrap()
}

/// The places over local directories, and the directory of the work place.
async fn local_places(max_bytes: u64) -> (PathBuf, Places) {
    let path = directory("work");
    let location = PlaceLocation::Local { path: path.clone() };
    (path, places(location, None, max_bytes).await)
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::new(text).unwrap()
}

/// The size and the whole content of the object at `at`.
async fn read(store: &dyn SharedStore, at: &str) -> Result<Option<(u64, Vec<u8>)>, StoreError> {
    let Some(mut opened) = store.open(&key(at)).await? else {
        return Ok(None);
    };
    let mut content = Vec::new();
    while let Some(part) = opened.content.next_part().await? {
        assert_ne!(part, Vec::<u8>::new());
        content.extend(part);
    }
    Ok(Some((opened.size, content)))
}

#[test]
fn cch_3_2_an_object_is_written_once_read_in_parts_and_removed() {
    block_on(async {
        let (path, places) = local_places(10_000_000).await;
        let store: &dyn SharedStore = places.work();
        let at = "cache/test/1.0.0/1-aa/k";
        assert_eq!(read(store, at).await, Ok(None));
        let content: Vec<u8> = (0..=250_u8).cycle().take(2_500_000).collect();
        assert_eq!(store.create(&key(at), content.clone()).await, Ok(true));
        assert_eq!(store.create(&key(at), vec![1]).await, Ok(false));
        assert_eq!(read(store, at).await, Ok(Some((2_500_000, content))));
        assert_eq!(places.work().fill().used_bytes, 2_500_000);
        for _ in 0..2 {
            assert_eq!(store.remove(&key(at), 2_500_000).await, Ok(()));
        }
        assert_eq!(read(store, at).await, Ok(None));
        assert_eq!(places.work().fill().used_bytes, 0);
        assert!(!path.join("cache/test").exists(), "no empty folder is left");
    });
}

#[test]
fn cch_5_4b_a_recount_sees_what_others_wrote_and_removed() {
    block_on(async {
        let (path, places) = local_places(1_000).await;
        let work = places.work();
        let store: &dyn SharedStore = work;
        ObjectStore::create(work, &key("closed-sessions/a"), vec![0; 100])
            .await
            .unwrap();
        let before = SystemClock::new().now_utc();
        store
            .create(&key("cache/t/1/f/a"), vec![0; 300])
            .await
            .unwrap();
        store
            .create(&key("cache/t/1/f/b"), vec![0; 399])
            .await
            .unwrap();
        assert!(!work.fill().is_near_full());
        fs::write(path.join("cache/t/1/f/c"), [0]).unwrap();
        let listed = store.recount(&[key("cache")]).await.unwrap();
        assert!(work.fill().is_near_full(), "800 of 1000");
        let mut found: Vec<_> = listed.iter().map(|e| (e.key.as_str(), e.size)).collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                ("cache/t/1/f/a", 300),
                ("cache/t/1/f/b", 399),
                ("cache/t/1/f/c", 1)
            ]
        );
        let minute = 60_000_000_000;
        for entry in &listed {
            let late = entry.written_at.unix_nanoseconds() - before.unix_nanoseconds();
            assert!(late.abs() < minute, "{late}");
        }
        fs::remove_file(path.join("cache/t/1/f/b")).unwrap();
        assert_eq!(store.recount(&[]).await.unwrap(), []);
        assert_eq!(work.fill().used_bytes, 401);
        assert!(!work.fill().is_near_full());
    });
}

#[test]
fn cch_5_4b_a_full_place_refuses_an_entry_and_writes_nothing() {
    block_on(async {
        let (_, places) = local_places(100).await;
        let store: &dyn SharedStore = places.work();
        let refused = store.create(&key("cache/t/1/f/a"), vec![0; 101]).await;
        assert_eq!(refused, Err(StoreError::Full));
        assert_eq!(read(store, "cache/t/1/f/a").await, Ok(None));
    });
}

#[test]
fn cch_5_4b_entries_leave_the_closed_sessions_their_room() {
    block_on(async {
        let (_, places) = local_places(1_000).await;
        let work = places.work();
        let store: &dyn SharedStore = work;
        let rooms: Vec<_> = (0..10).filter_map(|_| store.admit(300)).collect();
        assert_eq!(rooms.len(), 2, "600 of 1000, and 900 would pass 800");
        for (number, room) in rooms.into_iter().enumerate() {
            let entry = key(&format!("cache/t/1/f/{number}"));
            assert_eq!(store.create_in(room, &entry, vec![0; 300]).await, Ok(true));
        }
        let again = store.admit(200).unwrap();
        let first = key("cache/t/1/f/0");
        let written = store.create_in(again, &first, vec![0; 200]).await;
        assert_eq!(written, Ok(false));
        assert_eq!(work.fill().used_bytes, 600, "its room was given back");
        let closed = ObjectStore::create(work, &key("closed-sessions/a"), vec![0; 400]).await;
        assert!(closed.is_ok());
    });
}

/// A server that answers the listing that opens the place and then each of `responses`, and gives
/// the first line of each request it received after the first.
async fn server(responses: Vec<String>) -> (S3Endpoint, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let serving = tokio::spawn(async move {
        let mut lines = Vec::new();
        for response in std::iter::once(listing("")).chain(responses) {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            while !data.windows(4).any(|window| window == b"\r\n\r\n") {
                let mut buffer = [0; 4096];
                let read = stream.read(&mut buffer).await.unwrap();
                data.extend_from_slice(&buffer[..read]);
            }
            let head = String::from_utf8_lossy(&data);
            lines.push(head.lines().next().unwrap().to_owned());
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
        }
        lines.split_off(1)
    });
    let transport = Transport::DevelopmentAllowsHttp;
    let endpoint = S3Endpoint::new(&address, "us-east-1", true, transport).unwrap();
    (endpoint, serving)
}

/// A response of `status` that states `length` bytes and gives `body`.
fn response(status: &str, length: usize, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {length}\r\n\r\n{body}")
}

fn listing(contents: &str) -> String {
    let body =
        format!("<ListBucketResult><IsTruncated>false</IsTruncated>{contents}</ListBucketResult>");
    response("200 OK", body.len(), &body)
}

async fn bucket(responses: Vec<String>) -> (Places, JoinHandle<Vec<String>>) {
    let (endpoint, serving) = server(responses).await;
    let location = PlaceLocation::S3 {
        bucket: BucketName::new("work").unwrap(),
        credentials: SecretReference::named("work").unwrap(),
    };
    (places(location, Some(endpoint), 1_000).await, serving)
}

#[test]
fn cch_3_5_the_size_is_known_before_the_content_and_a_cut_content_fails() {
    block_on(async {
        let (places, serving) = bucket(vec![
            response("200 OK", 7, "content"),
            response("200 OK", 9, "content"),
            response("404 Not Found", 0, ""),
            response("503 Slow Down", 0, ""),
        ])
        .await;
        let store: &dyn SharedStore = places.work();
        let whole = Some((7, b"content".to_vec()));
        assert_eq!(read(store, "cache/k").await, Ok(whole));
        let mut cut = store.open(&key("cache/k")).await.unwrap().unwrap();
        assert_eq!(cut.size, 9);
        let ended = loop {
            match cut.content.next_part().await {
                Ok(Some(_)) => {}
                ended => break ended,
            }
        };
        assert_eq!(ended, Err(StoreError::Unavailable));
        assert_eq!(read(store, "cache/k").await, Ok(None));
        assert_eq!(read(store, "cache/k").await, Err(StoreError::Unavailable));
        assert_eq!(serving.await.unwrap(), ["GET /work/cache/k HTTP/1.1"; 4]);
    });
}

#[test]
fn cch_5_5_a_removal_is_one_request_and_a_listing_gives_the_instants_of_the_store() {
    block_on(async {
        let entry = "<Contents><Key>cache/k</Key><Size>30</Size>\
                     <LastModified>2026-11-28T00:00:00.000Z</LastModified></Contents>";
        let other = "<Contents><Key>closed-sessions/a</Key><Size>5</Size></Contents>";
        let undated = "<Contents><Key>cache/k</Key><Size>30</Size></Contents>";
        let (places, serving) = bucket(vec![
            listing(&format!("{entry}{other}")),
            response("204 No Content", 0, ""),
            listing(undated),
        ])
        .await;
        let store: &dyn SharedStore = places.work();
        let listed = store.recount(&[key("cache")]).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].key.as_str(), listed[0].size), ("cache/k", 30));
        let instant = parse_instant("2026-11-28T00:00:00Z").unwrap();
        assert_eq!(listed[0].written_at, instant);
        assert_eq!(places.work().fill().used_bytes, 35);
        store.remove(&key("cache/k"), 30).await.unwrap();
        assert_eq!(places.work().fill().used_bytes, 5);
        let undated = store.recount(&[key("cache")]).await;
        assert_eq!(undated, Err(StoreError::Unavailable));
        assert_eq!(places.work().fill().used_bytes, 5, "the count stays");
        let requests = serving.await.unwrap();
        assert_eq!(requests[1], "DELETE /work/cache/k HTTP/1.1");
    });
}

#[test]
fn cch_3_5_a_directory_that_is_gone_is_a_store_that_fails_and_not_an_empty_one() {
    block_on(async {
        let (path, places) = local_places(1_000).await;
        let store: &dyn SharedStore = places.work();
        assert!(store.create(&key("cache/k"), vec![1; 30]).await.unwrap());
        fs::remove_dir_all(path).unwrap();
        let listed = store.recount(&[key("cache")]).await;
        assert_eq!(listed, Err(StoreError::Unavailable));
        assert_eq!(places.work().fill().used_bytes, 30, "the count stays");
    });
}

#[test]
fn ops_2_6_the_opening_of_the_work_place_deletes_what_a_killed_writing_left() {
    block_on(async {
        let path = directory("work");
        let folder = path.join("cache/t/1/f");
        fs::create_dir_all(&folder).unwrap();
        let left = [
            path.join(".accipiter-staging-1-0"),
            folder.join(".accipiter-staging-1-1"),
        ];
        let kept = [folder.join("a"), folder.join(".other")];
        for file in left.iter().chain(&kept) {
            fs::write(file, [0; 10]).unwrap();
        }
        let location = PlaceLocation::Local { path: path.clone() };
        let places = places(location, None, 1_000).await;
        assert!(left.iter().all(|file| !file.exists()));
        assert!(kept.iter().all(|file| file.exists()));
        assert_eq!(places.work().fill().used_bytes, 10);
    });
}
