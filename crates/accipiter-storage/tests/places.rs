//! OPS-2.1, OPS-2.3, OPS-2.6 and OPS-2.7 on local places, without an object store server.
//! The conditional writes against a real S3-compatible server are in `object_storage.rs`. The
//! storage interface of `accipiter-ports` over a place (ENG-2.7) is checked here too.

#![cfg(test)]

use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_contracts::RequestId;
use accipiter_ports::{SeededRandomness, StoreError, TestClock, UtcTimestamp};
use accipiter_storage::places::{
    BucketName, ConditionalWrite, DeclarationFault, LocalDeclaration, MaxBytes, ObjectKey,
    ObjectPlace, PROBE_PREFIX, PlaceDeclaration, PlaceKind, PlaceLocation, Places, S3Endpoint,
    Shared, StorageDeclaration, StorageError, Transport, probe_conditional_writes,
};
use accipiter_storage::secrets::{SecretName, SecretsDirectory};

/// 2026-11-28T00:00:00Z, in nanoseconds since the Unix epoch.
const START: i128 = 1_795_824_000_000_000_000;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// A new, empty directory, private to its owner.
fn directory(test: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "accipiter-places-{}-{number}-{test}",
        std::process::id()
    ));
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

/// A secrets directory with one S3 credentials file per `(name, access key id)`.
fn secrets(test: &str, files: &[(&str, &str)]) -> SecretsDirectory {
    let path = directory(&format!("{test}-secrets"));
    for (name, access_key_id) in files {
        let file = path.join(name);
        fs::write(
            &file,
            format!("{access_key_id}\ninvented-secret-of-{name}\n"),
        )
        .unwrap();
        restrict(&file, 0o600);
    }
    SecretsDirectory::open(path).unwrap()
}

fn cap(bytes: u64) -> MaxBytes {
    MaxBytes::new(bytes).unwrap()
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::new(text).unwrap()
}

fn s3(bucket: &str, credentials: &str) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::from_url(&format!("s3://{bucket}")).unwrap(),
            credentials: SecretName::new(credentials).unwrap(),
        },
        max_bytes: cap(1_000),
    }
}

fn local(path: &Path, max_bytes: u64) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::Local {
            path: path.to_path_buf(),
        },
        max_bytes: cap(max_bytes),
    }
}

fn endpoint() -> S3Endpoint {
    S3Endpoint::new(
        "http://127.0.0.1:9",
        "us-east-1",
        true,
        Transport::DevelopmentAllowsHttp,
    )
    .unwrap()
}

/// Four separate local places under one new directory, each with the cap `max_bytes`.
fn local_declaration(test: &str, max_bytes: u64) -> (PathBuf, StorageDeclaration) {
    let root = directory(test);
    let place = |name: &str| {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        path
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: local(&place("durable"), max_bytes),
        durable_expiry: None,
        seals: local(&place("seals"), max_bytes),
        work: local(&place("work"), max_bytes),
        local_temporary: LocalDeclaration {
            path: place("local_temp"),
            max_bytes: cap(max_bytes),
        },
    };
    (root, declaration)
}

fn open(
    declaration: &StorageDeclaration,
    secrets: &SecretsDirectory,
) -> Result<Places, StorageError> {
    block_on(Places::open(
        declaration,
        secrets,
        Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(START))),
    ))
}

fn open_local(test: &str, max_bytes: u64) -> (PathBuf, Places) {
    let (root, declaration) = local_declaration(test, max_bytes);
    let places = open(&declaration, &secrets(test, &[])).unwrap();
    (root, places)
}

/// Every file under `root`, relative to it, with its content.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let content = fs::read(&path).unwrap();
                found.insert(path.strip_prefix(root).unwrap().to_path_buf(), content);
            }
        }
    }
    found
}

fn s3_declaration(seals: PlaceDeclaration) -> StorageDeclaration {
    let temporary = directory("s3-local-temp");
    StorageDeclaration {
        s3: Some(endpoint()),
        durable: s3("accipiter-durable", "storage_durable"),
        durable_expiry: None,
        seals,
        work: s3("accipiter-work", "storage_work"),
        local_temporary: LocalDeclaration {
            path: temporary,
            max_bytes: cap(1_000),
        },
    }
}

fn s3_secrets(test: &str) -> SecretsDirectory {
    secrets(
        test,
        &[
            ("storage_durable", "durable-key"),
            ("storage_seals", "seals-key"),
            ("storage_seals_copy", "durable-key"),
            ("storage_work", "work-key"),
        ],
    )
}

#[test]
fn ops_2_1_seals_in_the_durable_bucket_do_not_start() {
    let declaration = s3_declaration(s3("accipiter-durable", "storage_seals"));
    let error = open(&declaration, &s3_secrets("same-bucket")).unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Durable,
            shared: Shared::Bucket,
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
    assert_eq!(
        error.code().message(),
        "The seals place must be separate from the durable store."
    );
}

#[test]
fn ops_2_1_seals_with_the_durable_credentials_do_not_start() {
    let declaration = s3_declaration(s3("accipiter-seals", "storage_durable"));
    let error = open(&declaration, &s3_secrets("same-secret")).unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Durable,
            shared: Shared::Credentials,
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
}

#[test]
fn ops_2_1_seals_with_the_durable_access_key_under_another_secret_do_not_start() {
    let declaration = s3_declaration(s3("accipiter-seals", "storage_seals_copy"));
    let error = open(&declaration, &s3_secrets("same-key")).unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Durable,
            shared: Shared::Credentials,
        }
    );
}

#[test]
fn ops_2_1_seals_in_the_work_bucket_do_not_start() {
    let declaration = s3_declaration(s3("accipiter-work", "storage_seals"));
    let error = open(&declaration, &s3_secrets("work-bucket")).unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Work,
            shared: Shared::Bucket,
        }
    );
}

#[test]
fn ops_2_1_seals_inside_another_local_place_do_not_start() {
    let (_, mut declaration) = local_declaration("nested-seals", 1_000);
    let PlaceLocation::Local { path } = &declaration.work.location else {
        panic!("the work place is local");
    };
    let inside = path.join("seals");
    fs::create_dir(&inside).unwrap();
    declaration.seals = local(&inside, 1_000);
    let error = open(&declaration, &secrets("nested-seals", &[])).unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Work,
            shared: Shared::Directory,
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
}

#[test]
fn ops_2_1_separate_places_open_each_on_its_own() {
    let (root, places) = open_local("separate", 1_000);
    for kind in [
        PlaceKind::Durable,
        PlaceKind::Seals,
        PlaceKind::Work,
        PlaceKind::LocalTemporary,
    ] {
        let place = places.place(kind);
        assert_eq!(place.kind(), kind);
        block_on(place.write(&key("object"), kind.name().as_bytes().to_vec())).unwrap();
        let stored = fs::read(root.join(kind.name()).join("object")).unwrap();
        assert_eq!(stored, kind.name().as_bytes());
    }
}

#[test]
fn ops_2_1_an_s3_place_is_reached_only_through_storage_s3() {
    let mut declaration = s3_declaration(s3("accipiter-seals", "storage_seals"));
    declaration.s3 = None;
    let error = open(&declaration, &s3_secrets("no-endpoint")).unwrap_err();
    assert_eq!(
        error,
        StorageError::Declaration(DeclarationFault::S3EndpointMissing)
    );
    assert_eq!(error.code().text(), "ACC_ADM_CONFIG_INVALID");
}

#[test]
fn ops_2_1_an_unreadable_credential_does_not_start() {
    let declaration = s3_declaration(s3("accipiter-seals", "storage_missing"));
    let error = open(&declaration, &s3_secrets("missing-secret")).unwrap_err();
    assert_eq!(error.code().text(), "ACC_OPS_SECRET_INVALID");
    assert!(!error.to_string().contains("invented-secret"));
}

#[test]
fn ops_2_3_only_if_absent_rejects_the_second_write() {
    let (root, places) = open_local("only-if-absent", 1_000);
    let durable = places.durable();
    let first = block_on(durable.create(&key("models/active"), b"first".to_vec())).unwrap();
    assert!(matches!(first, ConditionalWrite::Written(_)));
    let second = block_on(durable.create(&key("models/active"), b"second".to_vec())).unwrap();
    assert_eq!(second, ConditionalWrite::Rejected);
    assert_eq!(
        fs::read(root.join("durable/models/active")).unwrap(),
        b"first"
    );
    assert_eq!(durable.fill().used_bytes, 5);
}

#[test]
fn ops_2_3_a_local_place_offers_no_only_if_unchanged() {
    let (_, places) = open_local("local-update", 1_000);
    let work = places.work();
    let ConditionalWrite::Written(version) =
        block_on(work.create(&key("jobs/1"), b"queued".to_vec())).unwrap()
    else {
        panic!("the first write is accepted");
    };
    let error = block_on(work.update(&key("jobs/1"), b"claimed".to_vec(), &version)).unwrap_err();
    assert_eq!(
        error,
        StorageError::ConditionalWriteUnsupported {
            place: PlaceKind::Work
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED");
    let stored = block_on(work.read(&key("jobs/1"))).unwrap().unwrap();
    assert_eq!(stored.bytes, b"queued");
}

#[test]
fn ops_2_3_the_probe_passes_and_leaves_its_object() {
    let (root, places) = open_local("probe", 1_000);
    let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(START));
    let randomness = SeededRandomness::new(99);
    block_on(probe_conditional_writes(
        places.durable(),
        &clock,
        &randomness,
    ))
    .unwrap();
    let listed = block_on(places.durable().list(Some(&key(PROBE_PREFIX)))).unwrap();
    assert_eq!(listed.len(), 1);
    let name = listed[0]
        .key
        .as_str()
        .strip_prefix("_accipiter/probes/")
        .unwrap();
    let identifier = RequestId::parse(name).unwrap();
    assert_eq!(
        i128::from(identifier.unix_milliseconds()),
        START / 1_000_000
    );
    assert!(root.join("durable/_accipiter/probes").join(name).is_file());
    let again = SeededRandomness::new(99);
    let (_, other) = open_local("probe-again", 1_000);
    block_on(probe_conditional_writes(other.durable(), &clock, &again)).unwrap();
    let listed_again = block_on(other.durable().list(None)).unwrap();
    assert_eq!(
        listed_again, listed,
        "same clock and randomness, same probe"
    );
}

#[test]
fn ops_2_6_a_write_past_the_cap_fails_and_leaves_the_place_untouched() {
    let (root, places) = open_local("cap", 100);
    let work = places.work();
    block_on(work.write(&key("cache/a"), vec![1; 60])).unwrap();
    let before = files(&root);
    for result in [
        block_on(work.write(&key("cache/b"), vec![2; 41])).map(|_| ()),
        block_on(work.create(&key("cache/c"), vec![3; 41])).map(|_| ()),
        block_on(work.write(&key("cache/a"), vec![4; 101])).map(|_| ()),
    ] {
        let error = result.unwrap_err();
        assert_eq!(
            error,
            StorageError::Full {
                place: PlaceKind::Work
            }
        );
        assert_eq!(error.code().text(), "ACC_OPS_STORAGE_FULL");
        assert_eq!(error.code().message(), "Storage is full. Try again later.");
    }
    assert_eq!(files(&root), before);
    assert_eq!(work.fill().used_bytes, 60);
    block_on(work.write(&key("cache/b"), vec![2; 40])).unwrap();
    assert_eq!(work.fill().used_bytes, 100);
    block_on(work.write(&key("cache/a"), vec![5; 50])).unwrap();
    assert_eq!(
        work.fill().used_bytes,
        90,
        "a replaced object frees its bytes"
    );
    assert_eq!(
        places.durable().fill().used_bytes,
        0,
        "each place has its own cap"
    );
}

#[test]
fn ops_2_6_reaching_80_percent_is_reported() {
    let (_, places) = open_local("near-full", 100);
    let seals = places.seals();
    block_on(seals.write(&key("seal/1"), vec![0; 79])).unwrap();
    let fill = seals.fill();
    assert_eq!(fill.used_bytes, 79);
    assert_eq!(fill.max_bytes, cap(100));
    assert!(!fill.is_near_full());
    block_on(seals.write(&key("seal/2"), vec![0; 1])).unwrap();
    assert!(seals.fill().is_near_full());
}

#[test]
fn ops_2_6_objects_already_stored_count_at_open() {
    let (root, declaration) = local_declaration("stored-before", 100);
    fs::create_dir_all(root.join("durable/audit/2026")).unwrap();
    fs::write(root.join("durable/audit/2026/1"), vec![0; 30]).unwrap();
    fs::write(root.join("durable/receipt"), vec![0; 55]).unwrap();
    let places = open(&declaration, &secrets("stored-before", &[])).unwrap();
    assert_eq!(places.durable().fill().used_bytes, 85);
    assert!(places.durable().fill().is_near_full());
    let error = block_on(places.durable().write(&key("receipt-2"), vec![0; 16])).unwrap_err();
    assert_eq!(
        error,
        StorageError::Full {
            place: PlaceKind::Durable
        }
    );
    assert_eq!(MaxBytes::new(0), None);
}

#[test]
fn ops_2_7_writes_reach_only_the_declared_places() {
    let (root, places) = open_local("only-places", 1_000);
    block_on(places.durable().write(&key("audit/1"), b"a".to_vec())).unwrap();
    block_on(places.seals().create(&key("seal/1"), b"s".to_vec())).unwrap();
    block_on(places.work().write(&key("jobs/1/result"), b"w".to_vec())).unwrap();
    block_on(
        places
            .local_temporary()
            .write(&key("spool/1"), b"t".to_vec()),
    )
    .unwrap();
    let written: Vec<PathBuf> = files(&root).into_keys().collect();
    assert_eq!(
        written,
        [
            "durable/audit/1",
            "local_temp/spool/1",
            "seals/seal/1",
            "work/jobs/1/result",
        ]
        .map(PathBuf::from)
    );
}

#[test]
fn aud_1_3_the_storage_interface_rejects_a_second_write_of_the_same_key() {
    let (root, places) = open_local("interface-only-if-absent", 1_000);
    let durable = places.durable();
    let record = key("audit/chain/00000000000000000001.json");
    let first = block_on(accipiter_ports::ObjectStore::create(
        durable,
        &record,
        b"first".to_vec(),
    ))
    .unwrap();
    assert!(matches!(first, ConditionalWrite::Written(_)));
    let second = block_on(accipiter_ports::ObjectStore::create(
        durable,
        &record,
        b"second".to_vec(),
    ))
    .unwrap();
    assert_eq!(second, ConditionalWrite::Rejected);
    assert_eq!(
        fs::read(root.join("durable/audit/chain/00000000000000000001.json")).unwrap(),
        b"first"
    );
    let stored = block_on(accipiter_ports::ObjectStore::read(durable, &record))
        .unwrap()
        .unwrap();
    assert_eq!(stored.bytes, b"first");
}

#[test]
fn eng_2_7_the_storage_interface_lists_by_prefix_in_order_and_reports_a_full_place() {
    let (_, places) = open_local("interface-list", 10);
    let durable = places.durable();
    for name in ["audit/c/2.json", "audit/c/1.json", "other/1.json"] {
        block_on(accipiter_ports::ObjectStore::create(
            durable,
            &key(name),
            b"x".to_vec(),
        ))
        .unwrap();
    }
    let listed = block_on(accipiter_ports::ObjectStore::list(
        durable,
        Some(&key("audit/c")),
    ))
    .unwrap();
    let keys: Vec<&str> = listed.iter().map(|entry| entry.key.as_str()).collect();
    assert_eq!(keys, ["audit/c/1.json", "audit/c/2.json"]);
    let full = block_on(accipiter_ports::ObjectStore::create(
        durable,
        &key("audit/c/3.json"),
        vec![0; 8],
    ));
    assert_eq!(full, Err(StoreError::Full));
    assert_eq!(full.unwrap_err().code().text(), "ACC_OPS_STORAGE_FULL");
}

#[test]
fn ops_2_5_the_work_place_deletes_and_frees_the_bytes_of_the_object() {
    let (root, places) = open_local("work-delete", 1_000);
    let work = places.work();
    block_on(work.create(&key("closed-sessions/a.json"), vec![1; 40])).unwrap();
    assert_eq!(work.fill().used_bytes, 40);
    block_on(work.delete(&key("closed-sessions/a.json"))).unwrap();
    assert_eq!(
        block_on(work.read(&key("closed-sessions/a.json"))).unwrap(),
        None
    );
    assert!(!root.join("work/closed-sessions/a.json").exists());
    assert_eq!(work.fill().used_bytes, 0);
    block_on(work.delete(&key("closed-sessions/absent.json"))).unwrap();
    block_on(work.create(&key("closed-sessions/b.json"), vec![2; 10])).unwrap();
    block_on(accipiter_ports::WorkStore::delete(
        work,
        &key("closed-sessions/b.json"),
    ))
    .unwrap();
    assert_eq!(work.fill().used_bytes, 0);
}

/// Tells, by the type alone, whether a place offers deletion: the method of `Deletes` applies
/// only to a [`accipiter_ports::WorkStore`], and the one of `KeepsEverything` to any other type.
struct Probe<T>(std::marker::PhantomData<T>);

trait Deletes {
    fn deletes(&self) -> bool {
        true
    }
}

impl<T: accipiter_ports::WorkStore> Deletes for Probe<T> {}

trait KeepsEverything {
    fn deletes(&self) -> bool {
        false
    }
}

impl<T> KeepsEverything for &Probe<T> {}

#[test]
fn ops_2_2_only_the_type_of_the_work_place_offers_deletion() {
    use accipiter_storage::places::{Place, WorkPlace};
    let (_, places) = open_local("only-work-deletes", 1_000);
    let durable: &Place = places.durable();
    let seals: &Place = places.seals();
    let work: &WorkPlace = places.work();
    let unchanged: &Place = places.place(PlaceKind::Work);
    assert_eq!(durable.kind(), PlaceKind::Durable);
    assert_eq!(seals.kind(), PlaceKind::Seals);
    assert_eq!(work.kind(), PlaceKind::Work);
    assert_eq!(unchanged.kind(), PlaceKind::Work);
    assert!(!(&Probe::<Place>(std::marker::PhantomData)).deletes());
    assert!(Probe::<WorkPlace>(std::marker::PhantomData).deletes());
}
