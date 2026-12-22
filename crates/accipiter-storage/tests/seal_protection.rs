//! OPS-2.11 and OPS-2.12 on local directories: the protection of the seal files by the operating
//! system (test case 15 of `spec/architecture/storage.md`), and the copy of the seals, a place
//! that shares nothing with the others (test case 17a).

#![cfg(test)]

use std::fs::{self, OpenOptions};
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{TestClock, UtcTimestamp};
use accipiter_storage::places::{
    AuditProtection, BucketName, LocalDeclaration, MaxBytes, ObjectKey, ObjectPlace,
    PlaceDeclaration, PlaceKind, PlaceLocation, Places, S3Endpoint, Shared, StorageDeclaration,
    StorageError, Transport,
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
        "accipiter-seal-protection-{}-{number}-{test}",
        std::process::id()
    ));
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

fn local(path: &Path) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::Local {
            path: path.to_path_buf(),
        },
        max_bytes: MaxBytes::new(10_000).unwrap(),
    }
}

/// Four separate local places under one new directory, and the directory of a copy beside them.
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
        seals_copy: Some(local(&place("copy"))),
    };
    (root, declaration)
}

fn open(declaration: &StorageDeclaration, test: &str) -> Result<Places, StorageError> {
    let secrets = SecretsDirectory::open(directory(&format!("{test}-secrets"))).unwrap();
    block_on(Places::open(
        declaration,
        &secrets,
        Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(START))),
    ))
}

/// Lifts the flags the test may have set, so that its directory can be removed: the owner of
/// the computer can (OPS-2.11).
fn release(path: &Path) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("chattr")
        .arg("-i")
        .arg(path)
        .status();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("chflags")
        .arg("nouchg")
        .arg(path)
        .status();
    if let Ok(metadata) = fs::metadata(path) {
        let mut permissions = metadata.permissions();
        #[allow(
            clippy::permissions_set_readonly_false,
            reason = "the test gives the file back to its owner to remove it"
        )]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}

/// Whether this process writes to a file that is read-only for every user, as an administrator
/// does on Unix.
fn bypasses_permissions(root: &Path) -> bool {
    let probe = root.join("probe");
    fs::write(&probe, b"probe").unwrap();
    let mut permissions = fs::metadata(&probe).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&probe, permissions).unwrap();
    let written = OpenOptions::new().write(true).open(&probe).is_ok();
    release(&probe);
    written
}

/// Test case 15: another program tries to overwrite a seal file.
#[test]
fn ops_2_11_test_case_15_a_seal_file_is_protected_by_the_operating_system() {
    let (root, declaration) = declaration("case-15");
    let places = open(&declaration, "case-15").unwrap();
    let key = ObjectKey::new("seals/00000000000000000001.json").unwrap();
    block_on(places.seals().create(&key, b"{\"seal_seq\":1}".to_vec())).unwrap();
    let protections = places.seals().seal_protections();
    let protection = protections[key.as_str()];
    assert!(protection.read_only);
    assert_eq!(protection.deny_entry, cfg!(windows));
    if cfg!(target_os = "macos") {
        assert!(protection.immutable, "the user-immutable flag");
    }
    if cfg!(not(any(target_os = "macos", target_os = "linux"))) {
        assert!(!protection.immutable);
    }
    let file = root
        .join("seals")
        .join("seals")
        .join("00000000000000000001.json");
    let overwritten = OpenOptions::new()
        .write(true)
        .open(&file)
        .and_then(|mut opened| opened.write_all(b"{}"));
    if protection.immutable || !bypasses_permissions(&root) {
        assert!(overwritten.is_err(), "refused by the operating system");
        assert_eq!(fs::read(&file).unwrap(), b"{\"seal_seq\":1}");
    }
    let durable = ObjectKey::new("receipts/one.json").unwrap();
    block_on(places.durable().write(&durable, b"{}".to_vec())).unwrap();
    assert!(places.durable().seal_protections().is_empty());
    assert_eq!(places.seals().seal_protections().len(), 1);
    release(&file);
    drop(places);
    let _ = fs::remove_dir_all(&root);
}

/// The copy is opened as a fifth place, and the protection of the audit log names it (OPS-2.12,
/// OPS-2.13).
#[test]
fn ops_2_12_the_copy_is_a_place_of_its_own() {
    let (root, declaration) = declaration("copy");
    let places = open(&declaration, "copy").unwrap();
    let copy = places.seals_copy().unwrap();
    assert_eq!(copy.kind(), PlaceKind::SealsCopy);
    assert_eq!(PlaceKind::SealsCopy.name(), "seals_copy");
    let key = ObjectKey::new("seals/00000000000000000001.json").unwrap();
    block_on(copy.create(&key, b"{}".to_vec())).unwrap();
    assert_eq!(
        fs::read(
            root.join("copy")
                .join("seals")
                .join("00000000000000000001.json")
        )
        .unwrap(),
        b"{}"
    );
    assert!(copy.seal_protections().is_empty());
    assert_eq!(
        AuditProtection::of(&declaration),
        AuditProtection::LocalWithCopy
    );
    drop(places);
    let _ = fs::remove_dir_all(&root);
}

/// Test case 17a, for directories: a copy inside the seals directory, or the durable one.
#[test]
fn ops_2_12_test_case_17a_a_copy_that_nests_with_another_place_does_not_start() {
    let (root, mut declaration) = declaration("case-17a");
    for (inside, other) in [("seals", PlaceKind::Seals), ("durable", PlaceKind::Durable)] {
        let nested = root.join(inside).join("copy");
        fs::create_dir_all(&nested).unwrap();
        declaration.seals_copy = Some(local(&nested));
        let error = open(&declaration, "case-17a").unwrap_err();
        assert_eq!(
            error,
            StorageError::SealsCopyNotSeparate {
                other,
                shared: Shared::Directory,
            }
        );
        assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
    }
    let _ = fs::remove_dir_all(&root);
}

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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    SecretsDirectory::open(path).unwrap()
}

fn s3(bucket: &str, credentials: &str) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::from_url(&format!("s3://{bucket}")).unwrap(),
            credentials: SecretName::new(credentials).unwrap(),
        },
        max_bytes: MaxBytes::new(1_000).unwrap(),
    }
}

fn s3_declaration(seals: PlaceDeclaration) -> StorageDeclaration {
    StorageDeclaration {
        s3: Some(
            S3Endpoint::new(
                "http://127.0.0.1:9",
                "us-east-1",
                true,
                Transport::DevelopmentAllowsHttp,
            )
            .unwrap(),
        ),
        durable: s3("accipiter-durable", "storage_durable"),
        durable_expiry: None,
        seals,
        work: s3("accipiter-work", "storage_work"),
        local_temporary: LocalDeclaration {
            path: directory("s3-local-temp"),
            max_bytes: MaxBytes::new(1_000).unwrap(),
        },
        seals_copy: None,
    }
}

fn open_with(
    declaration: &StorageDeclaration,
    secrets: &SecretsDirectory,
) -> Result<Places, StorageError> {
    block_on(Places::open(
        declaration,
        secrets,
        Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(START))),
    ))
}

#[test]
fn ops_2_12_test_case_17a_a_copy_with_the_credentials_or_bucket_of_another_place_does_not_start() {
    let secrets = secrets(
        "copy-credentials",
        &[
            ("storage_durable", "durable-key"),
            ("storage_seals", "seals-key"),
            ("storage_copy", "copy-key"),
            ("storage_copy_durable_key", "durable-key"),
            ("storage_work", "work-key"),
        ],
    );
    let cases = [
        (
            s3("accipiter-copy", "storage_seals"),
            PlaceKind::Seals,
            Shared::Credentials,
        ),
        (
            s3("accipiter-copy", "storage_copy_durable_key"),
            PlaceKind::Durable,
            Shared::Credentials,
        ),
        (
            s3("accipiter-seals", "storage_copy"),
            PlaceKind::Seals,
            Shared::Bucket,
        ),
    ];
    for (copy, other, shared) in cases {
        let mut declaration = s3_declaration(s3("accipiter-seals", "storage_seals"));
        declaration.seals_copy = Some(copy);
        let error = open_with(&declaration, &secrets).unwrap_err();
        assert_eq!(error, StorageError::SealsCopyNotSeparate { other, shared });
        assert_eq!(error.code().text(), "ACC_OPS_SEALS_NOT_SEPARATE");
    }
}
