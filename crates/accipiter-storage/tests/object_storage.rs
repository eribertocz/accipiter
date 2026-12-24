//! OPS-2.3 against a real S3-compatible server, not an in-memory fake (TST-3.6): "only if
//! absent", "only if unchanged" and the start-up probe on a durable place in a bucket; and the
//! second write at an existing key rejected, so nothing is overwritten (OPS-2.2).
//!
//! The tests need the server running, so they are ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the bucket. The server is reached at `ACCIPITER_TEST_S3_ENDPOINT`, with the
//! credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`,
//! which the job generates for the run. The work place is in the bucket `accipiter-work`, where
//! deletion is checked (OPS-2.5). The seals and temporary places are local directories, so the
//! seals place shares nothing with the buckets (OPS-2.1).

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_ports::{Clock as _, SystemClock, SystemRandomness, generate_request_id};
use accipiter_storage::places::{
    BucketName, ConditionalWrite, LocalDeclaration, MaxBytes, ObjectKey, ObjectPlace, PROBE_PREFIX,
    PlaceDeclaration, PlaceLocation, Places, S3Endpoint, StorageDeclaration, Transport,
    probe_conditional_writes,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};

/// The bucket the `object-storage` job creates for the durable place.
const DURABLE_BUCKET: &str = "accipiter-durable";

/// The bucket the `object-storage` job creates for the work place.
const WORK_BUCKET: &str = "accipiter-work";

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// A word that no earlier run used, so each run writes its own keys.
fn unique() -> String {
    generate_request_id(&SystemClock::new(), &SystemRandomness::new())
        .unwrap()
        .to_string()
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

/// A secrets directory under `root` with the credentials of the server in `storage_durable`.
fn secrets(root: &Path) -> SecretReader {
    let secrets = new_directory(root, "secrets");
    let credentials = secrets.join("storage_durable");
    fs::write(
        &credentials,
        format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
        ),
    )
    .unwrap();
    restrict(&credentials, 0o600);
    SecretReader::open(secrets).unwrap()
}

/// The places of one replica: the durable and work places in the real buckets, the others
/// local.
fn open_replica(name: &str) -> Places {
    let root = std::env::temp_dir().join(format!("accipiter-object-storage-{}", unique()));
    let secrets = secrets(&root);
    let max_bytes = MaxBytes::new(1 << 20).unwrap();
    let local = |place: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(&root, &format!("{name}-{place}")),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: Some(
            S3Endpoint::new(
                &variable("ACCIPITER_TEST_S3_ENDPOINT"),
                "us-east-1",
                true,
                Transport::DevelopmentAllowsHttp,
            )
            .unwrap(),
        ),
        durable: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(DURABLE_BUCKET).unwrap(),
                credentials: SecretReference::named("storage_durable").unwrap(),
            },
            max_bytes,
        },
        durable_expiry: None,
        seals: local("seals"),
        work: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(WORK_BUCKET).unwrap(),
                credentials: SecretReference::named("storage_durable").unwrap(),
            },
            max_bytes,
        },
        local_temporary: LocalDeclaration {
            path: new_directory(&root, &format!("{name}-local_temp")),
            max_bytes,
        },
        seals_copy: None,
    };
    block_on(Places::open(
        &declaration,
        &secrets,
        Arc::new(SystemClock::new()),
    ))
    .unwrap()
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::new(text).unwrap()
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_3_only_if_absent_rejects_the_second_write_of_the_same_key() {
    let places = open_replica("absent");
    let durable = places.durable();
    let active = key(&format!("tests/{}/models/active", unique()));
    let first = block_on(durable.create(&active, b"model-a".to_vec())).unwrap();
    assert!(matches!(first, ConditionalWrite::Written(_)), "{first:?}");
    let second = block_on(durable.create(&active, b"model-b".to_vec())).unwrap();
    assert_eq!(second, ConditionalWrite::Rejected);
    let stored = block_on(durable.read(&active)).unwrap().unwrap();
    assert_eq!(stored.bytes, b"model-a");
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_3_two_replicas_create_the_same_key_and_only_one_wins() {
    let first = open_replica("first");
    let second = open_replica("second");
    let claim = key(&format!("tests/{}/jobs/1/claim", unique()));
    let outcomes = [
        block_on(first.durable().create(&claim, b"replica-1".to_vec())).unwrap(),
        block_on(second.durable().create(&claim, b"replica-2".to_vec())).unwrap(),
    ];
    let written = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, ConditionalWrite::Written(_)))
        .count();
    assert_eq!(written, 1, "{outcomes:?}");
    assert_eq!(outcomes[1], ConditionalWrite::Rejected);
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_3_only_if_unchanged_rejects_a_stale_version() {
    let first = open_replica("unchanged-1");
    let second = open_replica("unchanged-2");
    let active = key(&format!("tests/{}/models/active", unique()));
    let ConditionalWrite::Written(original) =
        block_on(first.durable().create(&active, b"model-a".to_vec())).unwrap()
    else {
        panic!("the first write is accepted");
    };
    let read = block_on(second.durable().read(&active)).unwrap().unwrap();
    assert_eq!(read.version, original);
    let updated = block_on(
        first
            .durable()
            .update(&active, b"model-b".to_vec(), &original),
    )
    .unwrap();
    let ConditionalWrite::Written(current) = updated else {
        panic!("the update with the current version is accepted: {updated:?}");
    };
    assert_ne!(current, original);
    let stale = block_on(
        second
            .durable()
            .update(&active, b"model-c".to_vec(), &read.version),
    )
    .unwrap();
    assert_eq!(stale, ConditionalWrite::Rejected);
    let stored = block_on(second.durable().read(&active)).unwrap().unwrap();
    assert_eq!(stored.bytes, b"model-b");
    assert_eq!(stored.version, current);
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_3_the_probe_passes_on_the_real_server() {
    let places = open_replica("probe");
    let durable = places.durable();
    let before = block_on(durable.list(Some(&key(PROBE_PREFIX)))).unwrap();
    block_on(probe_conditional_writes(
        durable,
        &SystemClock::new(),
        &SystemRandomness::new(),
    ))
    .unwrap();
    let after = block_on(durable.list(Some(&key(PROBE_PREFIX)))).unwrap();
    assert_eq!(after.len(), before.len() + 1, "the probe object is kept");
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_2_a_second_write_at_an_existing_key_is_rejected_by_the_real_store() {
    let places = open_replica("append-only");
    let durable = places.durable();
    let record = key(&format!("tests/{}/audit/1.json", unique()));
    let first = block_on(durable.create(&record, b"record-1".to_vec())).unwrap();
    assert!(matches!(first, ConditionalWrite::Written(_)), "{first:?}");
    for attempt in [b"record-2".to_vec(), b"record-1".to_vec(), Vec::new()] {
        let again = block_on(durable.create(&record, attempt)).unwrap();
        assert_eq!(again, ConditionalWrite::Rejected, "nothing is overwritten");
    }
    let stored = block_on(durable.read(&record)).unwrap().unwrap();
    assert_eq!(stored.bytes, b"record-1");
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ops_2_5_the_work_place_deletes_in_its_bucket() {
    let first = open_replica("work-1");
    let second = open_replica("work-2");
    let closed = key(&format!("tests/{}/closed-sessions/a.json", unique()));
    let written = block_on(first.work().create(&closed, b"{}".to_vec())).unwrap();
    assert!(
        matches!(written, ConditionalWrite::Written(_)),
        "{written:?}"
    );
    let listed = block_on(second.work().list(Some(&closed))).unwrap();
    assert_eq!(listed.len(), 1);
    block_on(second.work().delete(&closed)).unwrap();
    assert_eq!(block_on(first.work().read(&closed)).unwrap(), None);
    block_on(first.work().delete(&closed)).unwrap();
}

/// What the shared tier of the cache needs of the real store: the size before the content, one
/// writing for each key, the instant of the last writing, and a removal without asking first.
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_3_2_the_real_store_gives_sizes_instants_and_removes_without_asking() {
    use accipiter_ports::SharedStore;

    let places = open_replica("shared-store");
    let store: &dyn SharedStore = &places.work();
    let folder = key(&format!("cache-store-{}", unique()));
    let entry = key(&format!("{folder}/entry"));
    let content: Vec<u8> = (0..=250_u8).cycle().take(300_000).collect();
    block_on(async {
        assert!(store.open(&entry).await.unwrap().is_none());
        assert_eq!(store.create(&entry, content.clone()).await, Ok(true));
        assert_eq!(store.create(&entry, vec![1]).await, Ok(false));
        let mut opened = store.open(&entry).await.unwrap().unwrap();
        assert_eq!(opened.size, 300_000);
        let mut read = Vec::new();
        while let Some(part) = opened.content.next_part().await.unwrap() {
            read.extend(part);
        }
        assert!(read == content);
        let listed = store.recount(std::slice::from_ref(&folder)).await.unwrap();
        assert_eq!((listed.len(), listed[0].size), (1, 300_000));
        let now = SystemClock::new().now_utc().unix_nanoseconds();
        let late = now - listed[0].written_at.unix_nanoseconds();
        assert!(late.abs() < 60_000_000_000, "{late}");
        for _ in 0..2 {
            assert_eq!(store.remove(&entry, 300_000).await, Ok(()));
        }
        assert_eq!(store.recount(&[folder]).await, Ok(Vec::new()));
    });
}
