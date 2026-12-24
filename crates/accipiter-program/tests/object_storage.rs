//! The tier the replicas share, against a real S3-compatible server, not an in-memory fake
//! (TST-3.6): the cases of `shared_tier`, with three openings of one bucket.
//!
//! The tests need the server running, so they are ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the bucket `accipiter-work`. The server is reached at
//! `ACCIPITER_TEST_S3_ENDPOINT`, with the credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and
//! `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. Only these tests use the folders of the cache in that
//! bucket, one at a time, and each empties them first.

#![cfg(test)]

mod shared_tier;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{Clock as _, SystemClock, SystemRandomness, generate_request_id};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, S3Endpoint,
    StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use shared_tier::{Installation, cases};

/// The bucket the `object-storage` job creates for the work place.
const WORK_BUCKET: &str = "accipiter-work";

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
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

/// A secrets directory under `root` with the credentials of the server in `storage`.
fn secrets(root: &Path) -> SecretReader {
    let secrets = new_directory(root, "secrets");
    let credentials = secrets.join("storage");
    let content = format!(
        "{}\n{}\n",
        variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
        variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
    );
    fs::write(&credentials, content).unwrap();
    restrict(&credentials, 0o600);
    SecretReader::open(secrets).unwrap()
}

/// The places of one replica: the work place in the real bucket, the others local.
async fn open_replica() -> &'static Places {
    let unique = generate_request_id(&SystemClock::new(), &SystemRandomness::new()).unwrap();
    let root = std::env::temp_dir().join(format!("accipiter-shared-tier-{unique}"));
    let secrets = secrets(&root);
    let endpoint = variable("ACCIPITER_TEST_S3_ENDPOINT");
    let transport = Transport::DevelopmentAllowsHttp;
    let max_bytes = MaxBytes::new(250_000).unwrap();
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(&root, name),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: Some(S3Endpoint::new(&endpoint, "us-east-1", true, transport).unwrap()),
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(WORK_BUCKET).unwrap(),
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
    let clock = Arc::new(SystemClock::new());
    let places = Places::open(&declaration, &secrets, clock).await.unwrap();
    Box::leak(Box::new(places))
}

/// Runs `case` over the bucket, once no other case uses it.
fn run(case: impl AsyncFnOnce(&Installation)) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(async {
        let mut places = Vec::new();
        for _ in 0..3 {
            places.push(open_replica().await);
        }
        let now = SystemClock::new().now_utc();
        case(&Installation::over(&places, now).await).await;
    });
}

// Covers: behavior/cache.md#12
// Covers: behavior/cache.md#17
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_3_3_another_replica_finds_what_one_computed_in_the_real_store() {
    run(cases::another_replica_finds_what_one_computed);
}

// Covers: behavior/cache.md#13
// Covers: behavior/cache.md#14
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_4_3_what_does_not_verify_is_removed_in_the_real_store() {
    run(cases::what_does_not_verify_is_removed);
}

// Covers: behavior/cache.md#30
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_4_2_an_entry_of_another_engine_is_removed_in_the_real_store() {
    run(cases::an_entry_of_another_engine_is_removed);
}

// Covers: behavior/cache.md#18
// Covers: behavior/cache.md#31
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_4_4_other_keys_do_not_meet_in_the_real_store() {
    run(cases::other_keys_do_not_meet);
}

// Covers: behavior/cache.md#15
// Covers: behavior/cache.md#16
// Covers: behavior/cache.md#28
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_3_5_a_store_that_is_down_or_slow_is_a_miss_in_the_real_store() {
    run(cases::a_store_that_is_down_or_slow_is_a_miss);
}

// Covers: behavior/cache.md#29
// Covers: behavior/cache.md#29a
// Covers: behavior/cache.md#29b
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_3_5a_a_store_that_is_down_is_left_alone_in_the_real_store() {
    run(cases::a_store_that_is_down_is_left_alone);
}

// Covers: behavior/cache.md#19
// Covers: behavior/cache.md#32
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_5_4_one_replica_keeps_the_cap_in_the_real_store() {
    run(cases::one_replica_keeps_the_cap);
}

// Covers: behavior/cache.md#46
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_5_4b_no_replica_believes_the_work_place_is_full_in_the_real_store() {
    run(cases::no_replica_believes_the_work_place_is_full);
}
