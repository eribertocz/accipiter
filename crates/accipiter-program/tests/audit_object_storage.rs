//! The audit component against a real S3-compatible server, not an in-memory fake (TST-3.6,
//! decision 0071): records written by `accipiter-audit` through the durable place of
//! `accipiter-storage` in groups, then read back in order (AUD-1.1, AUD-1.3, AUD-1.6, AUD-3.5,
//! AUD-6.5).
//!
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the bucket `accipiter-durable`. The server is reached at
//! `ACCIPITER_TEST_S3_ENDPOINT`, with the credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and
//! `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. The seals, work and temporary places are local
//! directories, so the seals place shares nothing with the durable bucket (OPS-2.1).

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::{
    AuditEvent, AuditLog, MasterKey, Sealing, Status, SystemAction, SystemEvent,
};
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::audit_record::AuditRecord;
use accipiter_ports::{ObjectKey, ObjectStore, SystemClock, SystemRandomness};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, S3Endpoint,
    StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretName, SecretsDirectory};
use serde_json::Value;

/// The bucket the `object-storage` job creates for the durable place.
const DURABLE_BUCKET: &str = "accipiter-durable";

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

/// The places of one replica: the durable place in the real bucket, the others local.
fn open_replica(root: &Path) -> Places {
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
    let secrets = SecretsDirectory::open(secrets).unwrap();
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
        durable: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(DURABLE_BUCKET).unwrap(),
                credentials: SecretName::new("storage_durable").unwrap(),
            },
            max_bytes,
        },
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes,
        },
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
    let sealing = Sealing::new(MasterKey::new([0x5a; 32]), std::sync::Arc::new(randomness));
    let log = AuditLog::new(durable, clock, sealing).unwrap();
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
