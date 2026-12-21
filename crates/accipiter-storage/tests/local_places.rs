//! OPS-2.8 to OPS-2.10: the durable, seals and work places on local directories, and the test
//! cases 9 to 14 of `spec/architecture/storage.md`.

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use accipiter_ports::{SeededRandomness, TestClock, UtcTimestamp};
use accipiter_storage::places::{
    ConditionalWrite, ExpectedReplicas, LocalDeclaration, MaxBytes, ObjectKey, ObjectPlace,
    PlaceDeclaration, PlaceKind, PlaceLocation, Places, Shared, StorageDeclaration, StorageError,
    check_single_replica, probe_conditional_writes,
};
use accipiter_storage::secrets::SecretsDirectory;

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
        "accipiter-local-places-{}-{number}-{test}",
        std::process::id()
    ));
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    restrict(&path);
    path
}

#[cfg(unix)]
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path) {}

fn secrets(test: &str) -> SecretsDirectory {
    SecretsDirectory::open(directory(&format!("{test}-secrets"))).unwrap()
}

fn key(text: &str) -> ObjectKey {
    ObjectKey::new(text).unwrap()
}

fn local(path: &Path) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::Local {
            path: path.to_path_buf(),
        },
        max_bytes: MaxBytes::new(10_000).unwrap(),
    }
}

/// Four separate local places under one new directory.
fn declaration(test: &str) -> (PathBuf, StorageDeclaration) {
    let root = directory(test);
    let place = |name: &str| {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        path
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: local(&place("durable")),
        durable_expiry: None,
        seals: local(&place("seals")),
        work: local(&place("work")),
        local_temporary: LocalDeclaration {
            path: place("local_temp"),
            max_bytes: MaxBytes::new(10_000).unwrap(),
        },
        seals_copy: None,
    };
    (root, declaration)
}

fn open(declaration: &StorageDeclaration, test: &str) -> Result<Places, StorageError> {
    block_on(Places::open(
        declaration,
        &secrets(test),
        Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(START))),
    ))
}

fn open_declared(test: &str) -> (PathBuf, Places) {
    let (root, declaration) = declaration(test);
    let places = open(&declaration, test).unwrap();
    (root, places)
}

/// Test case 9: durable at `<root>/a`, seals at `<root>/a/seals`.
#[test]
fn ops_2_8_seals_inside_the_durable_directory_do_not_start() {
    let (root, mut declaration) = declaration("case-9");
    let durable = root.join("a");
    let seals = durable.join("seals");
    fs::create_dir_all(&seals).unwrap();
    declaration.durable = local(&durable);
    declaration.seals = local(&seals);
    let error = open(&declaration, "case-9").unwrap_err();
    assert_eq!(
        error,
        StorageError::SealsNotSeparate {
            other: PlaceKind::Durable,
            shared: Shared::Directory,
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
    assert!(!durable.join("_accipiter").exists(), "nothing is locked");
}

#[test]
fn ops_2_8_no_place_directory_is_inside_another() {
    let (root, mut declaration) = declaration("nested");
    let work = root.join("durable").join("work");
    fs::create_dir(&work).unwrap();
    declaration.work = local(&work);
    let error = open(&declaration, "nested").unwrap_err();
    assert_eq!(
        error,
        StorageError::PlacesNested {
            first: PlaceKind::Durable,
            second: PlaceKind::Work,
        }
    );
    assert_eq!(error.code().text(), "ACC_ADM_CONFIG_INVALID");
    let seals = root.join("durable").join("seals");
    fs::create_dir(&seals).unwrap();
    declaration.seals = local(&seals);
    let first = open(&declaration, "nested-before-seals").unwrap_err();
    assert_eq!(
        error, first,
        "the nesting is checked before the seals (#372)"
    );
    declaration.work = local(&root.join("durable"));
    let same = open(&declaration, "nested-same").unwrap_err();
    assert_eq!(error, same);
}

#[test]
fn ops_2_8_a_missing_or_unwritable_directory_does_not_start() {
    let (root, mut declaration) = declaration("missing");
    declaration.work = local(&root.join("absent"));
    let error = open(&declaration, "missing").unwrap_err();
    assert_eq!(
        error,
        StorageError::Unavailable {
            place: PlaceKind::Work
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_STORAGE_UNAVAILABLE");
    let file = root.join("a-file");
    fs::write(&file, b"not a directory").unwrap();
    declaration.work = local(&file);
    let error = open(&declaration, "not-a-directory").unwrap_err();
    assert_eq!(
        error,
        StorageError::Unavailable {
            place: PlaceKind::Work
        }
    );
}

/// Test case 10: a local durable place with `expected_replicas = 2`.
#[test]
fn ops_2_9_a_local_place_with_two_expected_replicas_does_not_start() {
    let (_, declaration) = declaration("case-10");
    let error = check_single_replica(&declaration, ExpectedReplicas::NotOne).unwrap_err();
    assert_eq!(
        error,
        StorageError::LocalPlaceShared {
            place: PlaceKind::Durable
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_LOCAL_PLACE_SHARED");
    assert_eq!(
        check_single_replica(&declaration, ExpectedReplicas::One),
        Ok(())
    );
}

/// Test cases 11 and 12: a second replica on the same directories does not start, and the
/// first keeps serving; once the first ends, a replica starts again.
#[test]
fn ops_2_9_one_replica_holds_the_lock_of_each_local_place() {
    let (root, declaration) = declaration("case-11");
    let first = open(&declaration, "case-11").unwrap();
    for place in ["durable", "seals", "work"] {
        assert!(
            root.join(place).join("_accipiter/lock").is_file(),
            "{place}"
        );
    }
    assert!(!root.join("local_temp/_accipiter").exists());
    let error = open(&declaration, "case-11-second").unwrap_err();
    assert_eq!(
        error,
        StorageError::LocalPlaceShared {
            place: PlaceKind::Durable
        }
    );
    assert_eq!(error.code().text(), "ACC_OPS_LOCAL_PLACE_SHARED");
    assert_eq!(
        error.code().message(),
        "A local storage directory is already used by another replica."
    );
    block_on(
        first
            .durable()
            .create(&key("audit/1"), b"still serving".to_vec()),
    )
    .unwrap();
    drop(first);
    let again = open(&declaration, "case-12").unwrap();
    let stored = block_on(again.durable().read(&key("audit/1")))
        .unwrap()
        .unwrap();
    assert_eq!(stored.bytes, b"still serving");
}

#[test]
fn ops_2_9_the_lock_of_one_place_alone_stops_the_start() {
    let (_, declaration) = declaration("seals-locked");
    let mut seals_only = declaration.clone();
    let (_, other) = self::declaration("seals-locked-other");
    seals_only.durable = other.durable;
    seals_only.work = other.work;
    let _held = open(&seals_only, "seals-locked-first").unwrap();
    let error = open(&declaration, "seals-locked-second").unwrap_err();
    assert_eq!(
        error,
        StorageError::LocalPlaceShared {
            place: PlaceKind::Seals
        }
    );
}

#[test]
fn ops_2_9_the_own_directory_is_never_data() {
    let (root, declaration) = declaration("own-directory");
    let places = open(&declaration, "own-directory").unwrap();
    let durable = places.durable();
    block_on(probe_conditional_writes(
        durable,
        &TestClock::new(UtcTimestamp::from_unix_nanoseconds(START)),
        &SeededRandomness::new(3),
    ))
    .unwrap();
    assert_eq!(block_on(durable.list(None)).unwrap(), []);
    assert_eq!(
        block_on(durable.read(&key("_accipiter/lock"))).unwrap(),
        None
    );
    let replaced = block_on(durable.write(&key("_accipiter/lock"), b"x".to_vec()));
    assert_eq!(
        replaced,
        Err(StorageError::Unavailable {
            place: PlaceKind::Durable
        })
    );
    assert!(root.join("durable/_accipiter/lock").is_file());
    assert_eq!(durable.fill().used_bytes, 0);
}

#[test]
fn ops_2_10_a_local_place_replaces_only_if_unchanged() {
    let (root, places) = open_declared("local-update");
    let work = places.work();
    let ConditionalWrite::Written(queued) =
        block_on(work.create(&key("jobs/1"), b"queued".to_vec())).unwrap()
    else {
        panic!("the first write is accepted");
    };
    let read = block_on(work.read(&key("jobs/1"))).unwrap().unwrap();
    assert_eq!(read.version, queued);
    let ConditionalWrite::Written(claimed) =
        block_on(work.update(&key("jobs/1"), b"claimed".to_vec(), &queued)).unwrap()
    else {
        panic!("the object is unchanged");
    };
    assert_ne!(claimed, queued);
    let stale = block_on(work.update(&key("jobs/1"), b"claimed again".to_vec(), &queued));
    assert_eq!(stale, Ok(ConditionalWrite::Rejected));
    let absent = block_on(work.update(&key("jobs/2"), b"claimed".to_vec(), &queued));
    assert_eq!(absent, Ok(ConditionalWrite::Rejected));
    assert_eq!(fs::read(root.join("work/jobs/1")).unwrap(), b"claimed");
    assert!(!root.join("work/jobs/2").exists());
    assert_eq!(work.fill().used_bytes, 7);
}

/// Test case 13: two writes "only if absent" of the same name at once, in one replica.
#[test]
fn ops_2_10_two_writes_only_if_absent_at_once_leave_the_first() {
    let (root, declaration) = declaration("case-13");
    let places = open(&declaration, "case-13").unwrap();
    for round in 0..50 {
        let name = format!("models/active-{round}");
        let barrier = Barrier::new(2);
        let outcomes: Vec<(u8, ConditionalWrite)> = std::thread::scope(|scope| {
            let writers: Vec<_> = [1_u8, 2]
                .into_iter()
                .map(|writer| {
                    let (places, barrier, name) = (&places, &barrier, &name);
                    scope.spawn(move || {
                        barrier.wait();
                        let bytes = vec![writer; 64];
                        let outcome = block_on(places.durable().create(&key(name), bytes));
                        (writer, outcome.unwrap())
                    })
                })
                .collect();
            writers
                .into_iter()
                .map(|writer| writer.join().unwrap())
                .collect()
        });
        let winners: Vec<u8> = outcomes
            .iter()
            .filter(|(_, outcome)| matches!(outcome, ConditionalWrite::Written(_)))
            .map(|(writer, _)| *writer)
            .collect();
        assert_eq!(winners.len(), 1, "round {round}");
        let rejected = outcomes
            .iter()
            .filter(|(_, outcome)| *outcome == ConditionalWrite::Rejected)
            .count();
        assert_eq!(rejected, 1, "round {round}");
        let stored = fs::read(root.join("durable").join(&name)).unwrap();
        assert_eq!(stored, vec![winners[0]; 64], "round {round}");
    }
    assert_eq!(places.durable().fill().used_bytes, 50 * 64);
    assert_staging_files_gone(&root.join("durable/models"));
}

/// Test case 14: the process is killed between the temporary file and the move. What it leaves
/// is a staging file: no partial file under the name, and the record was never confirmed.
#[test]
fn ops_2_10_a_write_killed_before_its_move_leaves_no_object() {
    let (root, declaration) = declaration("case-14");
    let chain = root.join("durable/audit/chain");
    fs::create_dir_all(&chain).unwrap();
    fs::write(chain.join(".accipiter-staging-4242-0"), b"{\"half\":").unwrap();
    let places = open(&declaration, "case-14").unwrap();
    let durable = places.durable();
    let record = key("audit/chain/00000000000000000001.json");
    assert_eq!(block_on(durable.read(&record)).unwrap(), None);
    assert_eq!(block_on(durable.list(None)).unwrap(), []);
    assert_eq!(durable.fill().used_bytes, 0);
    let written = block_on(durable.create(&record, b"{\"whole\":true}".to_vec())).unwrap();
    assert!(matches!(written, ConditionalWrite::Written(_)));
    let stored = block_on(durable.read(&record)).unwrap().unwrap();
    assert_eq!(stored.bytes, b"{\"whole\":true}");
}

/// No staging file is left under `directory` once the writes have returned.
fn assert_staging_files_gone(directory: &Path) {
    let staging: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert_eq!(staging, Vec::<String>::new());
}
