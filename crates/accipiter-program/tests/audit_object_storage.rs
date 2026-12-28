//! The audit component against a real S3-compatible server, not an in-memory fake (TST-3.6,
//! decision 0071): records written by `accipiter-audit` through the durable place of
//! `accipiter-storage` in groups, then read back in order (AUD-1.1, AUD-1.3, AUD-1.6, AUD-3.5,
//! AUD-6.5), and a seal written to the seals place and read back (AUD-7.1a, AUD-7.3). As a replica
//! does at start, the test first writes the public key of its seal key to `seal-keys/`
//! (AUD-8.3b): the buckets are shared by every test of the job, and the verification of the
//! upgrade test reads this seal with that key.
//!
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the buckets `accipiter-durable` and `accipiter-seals`. The server is reached at
//! `ACCIPITER_TEST_S3_ENDPOINT`, with the credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and
//! `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY` for the durable bucket, and
//! `ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY` for
//! the seals bucket, which shares nothing with the durable one (OPS-2.1). The work and
//! temporary places are local directories.

#![cfg(test)]

mod patient_audit;

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::{
    AuditEvent, AuditLog, CONFIRM_TIMEOUT_MS, GroupCommit, MasterKey, SealKey, SealRound,
    SealSettings, Sealer, Sealing, SealingMonitor, Status, SystemAction, SystemEvent, SystemWait,
};
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::audit_record::AuditRecord;
use accipiter_ports::{ObjectKey, ObjectStore, SystemClock, SystemRandomness};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, S3Endpoint,
    StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use patient_audit::patient_audit;
use serde_json::Value;

/// The bucket the `object-storage` job creates for the durable place.
const DURABLE_BUCKET: &str = "accipiter-durable";

/// The bucket the `object-storage` job creates for the seals place, with credentials of its own.
const SEALS_BUCKET: &str = "accipiter-seals";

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

/// Writes the S3 credentials of the variables `access_key` and `secret_key` as the secret
/// `name` of `secrets`.
fn write_credentials(secrets: &Path, name: &str, access_key: &str, secret_key: &str) {
    let credentials = secrets.join(name);
    fs::write(
        &credentials,
        format!("{}\n{}\n", variable(access_key), variable(secret_key)),
    )
    .unwrap();
    restrict(&credentials, 0o600);
}

/// The place of the bucket `name`, reached with the credentials of the secret `credentials`.
fn bucket(name: &str, credentials: &str, max_bytes: MaxBytes) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::new(name).unwrap(),
            credentials: SecretReference::named(credentials).unwrap(),
        },
        max_bytes,
    }
}

/// The places of one replica: the durable and seals places in the real buckets, the others
/// local.
fn open_replica(root: &Path) -> Places {
    let secrets = new_directory(root, "secrets");
    write_credentials(
        &secrets,
        "storage_durable",
        "ACCIPITER_TEST_S3_ACCESS_KEY_ID",
        "ACCIPITER_TEST_S3_SECRET_ACCESS_KEY",
    );
    write_credentials(
        &secrets,
        "storage_seals",
        "ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID",
        "ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY",
    );
    let secrets = SecretReader::open(secrets).unwrap();
    let max_bytes = MaxBytes::new(1 << 20).unwrap();
    let local = |place: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(root, place),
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
        durable: bucket(DURABLE_BUCKET, "storage_durable", max_bytes),
        durable_expiry: None,
        seals: bucket(SEALS_BUCKET, "storage_seals", max_bytes),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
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

/// Reads back every group of the chain `chain_id` from `durable`, in key order, checks the
/// layout (each group at the `seq` of its first record), the canonical form, the contract and
/// the links, and returns the action of each record (AUD-6.5).
fn read_back(durable: &impl ObjectStore, chain_id: &str, prefix: &ObjectKey) -> Vec<String> {
    let listed = block_on(durable.list(Some(prefix))).unwrap();
    let mut previous = Value::Null;
    let mut seen = Vec::new();
    for entry in &listed {
        let first = seen.len() as u64 + 1;
        assert_eq!(
            entry.key.as_str(),
            format!("audit/{chain_id}/{first:020}.json")
        );
        let stored = block_on(durable.read(&entry.key)).unwrap().unwrap();
        let group: Value = serde_json::from_slice(&stored.bytes).unwrap();
        assert_eq!(canonical_json(&group).unwrap().as_bytes(), stored.bytes);
        let Value::Array(records) = group else {
            panic!("an audit object is a group");
        };
        for record in records {
            accipiter_contracts::read_value::<AuditRecord>(&record).unwrap();
            assert_eq!(record["seq"], seen.len() as u64 + 1);
            assert_eq!(record["prev_hash"], previous);
            previous = record["hash"].clone();
            seen.push(record["asked"]["action"].as_str().unwrap().to_owned());
        }
    }
    seen
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn aud_1_6_records_are_written_to_the_durable_place_and_read_back_in_order() {
    let clock = SystemClock::new();
    let randomness = SystemRandomness::new();
    let root = std::env::temp_dir().join(format!(
        "accipiter-audit-object-storage-{}",
        accipiter_ports::generate_request_id(&clock, &randomness).unwrap()
    ));
    let places: &'static Places = Box::leak(Box::new(open_replica(&root)));
    let durable = places.durable();
    let sealing = Sealing::new(MasterKey::new([0x5a; 32]), Arc::new(randomness));
    let log = patient_audit(durable, clock, sealing);
    let actions = [
        SystemAction::PublicationAdopted,
        SystemAction::ModelActivated,
        SystemAction::WorkerLost,
        SystemAction::Shutdown,
    ];
    for action in actions {
        let event = AuditEvent::System(SystemEvent {
            action,
            status: Status::Ok,
        });
        block_on(log.record(&event)).unwrap();
    }
    assert!(log.is_ready());

    let seen = read_back(
        durable,
        &log.chain_id().to_string(),
        &log.chain_prefix().unwrap(),
    );
    assert_eq!(
        seen,
        [
            "startup",
            "publication_adopted",
            "model_activated",
            "worker_lost",
            "shutdown"
        ]
    );
    let _ = fs::remove_dir_all(root);
}

/// A monitor of sealing that keeps nothing.
struct Unwatched;

impl SealingMonitor for Unwatched {
    fn sealing_delay(&self, _delay: std::time::Duration) {}

    fn seal_delayed(&self) {}
}

/// The PKCS#8 v1 DER document of an invented Ed25519 key (RFC 8410).
fn seal_key() -> SealKey {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([0x5a; 32]);
    SealKey::from_pkcs8(&document).unwrap()
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn aud_7_1a_a_seal_is_written_to_the_seals_place_and_read_back() {
    let clock = SystemClock::new();
    let randomness = SystemRandomness::new();
    let root = std::env::temp_dir().join(format!(
        "accipiter-seal-object-storage-{}",
        accipiter_ports::generate_request_id(&clock, &randomness).unwrap()
    ));
    let places: &'static Places = Box::leak(Box::new(open_replica(&root)));
    let log = Arc::new(
        AuditLog::with_group_commit(
            places.durable(),
            clock,
            SystemWait::new(),
            Sealing::new(MasterKey::new([0x5a; 32]), Arc::new(randomness)),
            GroupCommit::new(5, 256, *CONFIRM_TIMEOUT_MS.end()).unwrap(),
        )
        .unwrap(),
    );
    let key = seal_key();
    block_on(accipiter_audit::publish_seal_key(places.seals(), &key)).unwrap();
    let sealer = Sealer::new(
        Arc::clone(&log),
        places.seals(),
        key,
        SealSettings::default(),
        Arc::new(Unwatched),
    );
    block_on(async {
        log.start().await.unwrap();
        let SealRound::Stored(number) = sealer.shutdown().await.unwrap() else {
            panic!("the shutdown stores the last seal");
        };
        let key = ObjectKey::new(&format!("seals/{:020}.json", number.get())).unwrap();
        let stored = places.seals().read(&key).await.unwrap().unwrap();
        let seal: Value = serde_json::from_slice(&stored.bytes).unwrap();
        assert_eq!(canonical_json(&seal).unwrap().as_bytes(), stored.bytes);
        assert_eq!(seal["seal_seq"], number.get());
        assert_eq!(seal["kid"], sealer.kid());
        let chain_id = log.chain_id().to_string();
        let covered = seal["chains"]
            .as_array()
            .unwrap()
            .iter()
            .find(|chain| chain["chain_id"] == chain_id.as_str())
            .unwrap();
        assert_eq!(covered["seq"], 2);
        assert!(places.durable().read(&key).await.unwrap().is_none());
    });
    let _ = fs::remove_dir_all(root);
}
