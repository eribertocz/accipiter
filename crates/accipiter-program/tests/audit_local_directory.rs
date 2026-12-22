//! The audit log of an installation on local directories (OPS-2.8): `accipiter audit verify`
//! run as a binary over it (AUD-8.4a, test cases 4d and 4e of `reading-and-expiry.md`), and an
//! expiry that deletes in the local durable place as the process writes (AUD-9.9).

#![cfg(test)]

mod common;

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditLog, AuditMonitor, Expiry, MasterKey, SealKey, SealSettings, Sealer, Sealing,
    SealingMonitor, publish_seal_key,
};
use accipiter_core::interfaces::AuditTrail;
use accipiter_ports::{
    AuditRange, ObjectKey, ObjectStore, SeededRandomness, SystemClock, SystemRandomness, TestClock,
    UtcTimestamp, parse_instant,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretsDirectory;
use common::run_with;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// A new directory under the temporary directory, readable by its owner only.
fn private_directory(path: PathBuf) -> PathBuf {
    if path.exists() {
        fs::remove_dir_all(&path).unwrap();
    }
    fs::create_dir_all(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}

/// The root of a test's installation.
fn root(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "accipiter-audit-local-{}-{test}",
        std::process::id()
    ));
    private_directory(root)
}

/// The PKCS#8 v1 DER document of the Ed25519 key of the 32-byte `seed` (RFC 8410).
fn pkcs8(seed: u8) -> Vec<u8> {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([seed; 32]);
    document
}

/// The places of the installation under `root`, each a local directory.
fn declaration(root: &Path) -> StorageDeclaration {
    let max_bytes = MaxBytes::new(1 << 24).unwrap();
    let place = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: root.join(name),
        },
        max_bytes,
    };
    StorageDeclaration {
        s3: None,
        durable: place("durable"),
        durable_expiry: None,
        seals: place("seals"),
        work: place("work"),
        local_temporary: LocalDeclaration {
            path: root.join("local_temp"),
            max_bytes,
        },
        seals_copy: None,
    }
}

/// Opens the places of the installation under `root`, creating their directories.
fn open(root: &Path) -> &'static Places {
    for name in ["durable", "seals", "work", "local_temp"] {
        private_directory(root.join(name));
    }
    let secrets = SecretsDirectory::open(private_directory(root.join("secrets"))).unwrap();
    let clock = Arc::new(SystemClock::new());
    let opened = block_on(Places::open(&declaration(root), &secrets, clock)).unwrap();
    Box::leak(Box::new(opened))
}

/// The sealing of an invented master key, drawing period keys from `randomness` (AUD-5.2a).
fn sealing(randomness: Arc<dyn accipiter_ports::Randomness>) -> Sealing {
    Sealing::new(MasterKey::new([0x5a; 32]), randomness)
}

struct Quiet;

impl SealingMonitor for Quiet {
    fn sealing_delay(&self, _delay: Duration) {}
    fn seal_delayed(&self) {}
}

impl AuditMonitor for Quiet {
    fn integrity_broken(&self) {}
    fn expiry_failed(&self) {}
    fn expiry_recovered(&self) {}
}

/// The configuration of the installation under `root`, from the valid fixture with every place
/// a local directory of one replica (OPS-2.8, OPS-2.9).
fn configuration(root: &Path) -> PathBuf {
    let url = |name: &str| {
        let path = root.join(name).to_string_lossy().replace('\\', "/");
        let path = path.trim_start_matches('/').to_owned();
        format!("url = \"file:///{path}\"\n")
    };
    let text = fs::read_to_string(common::fixtures().join("valid.toml"))
        .unwrap()
        .replace(
            "url = \"s3://accipiter-durable\"\ncredentials = \"secret:storage_durable\"\n",
            &url("durable"),
        )
        .replace(
            "url = \"s3://accipiter-seals\"\ncredentials = \"secret:storage_seals\"\n",
            &url("seals"),
        )
        .replace(
            "url = \"s3://accipiter-work\"\ncredentials = \"secret:storage_work\"\n",
            &url("work"),
        )
        .replace(
            "directory = \"/run/secrets/accipiter\"",
            &format!(
                "directory = \"{}\"",
                root.join("secrets").to_string_lossy().replace('\\', "/")
            ),
        );
    let path = root.join("accipiter.toml");
    fs::write(
        &path,
        format!("{text}\n[deployment]\nexpected_replicas = 1\n"),
    )
    .unwrap();
    path
}

/// Writes a chain closed by an orderly shutdown, its seals and the public seal key, then closes
/// the places.
fn write_sealed_chain(places: &'static Places) {
    let log = Arc::new(
        AuditLog::new(
            places.durable(),
            SystemClock::new(),
            sealing(Arc::new(SystemRandomness::new())),
        )
        .unwrap(),
    );
    let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
    block_on(async {
        publish_seal_key(places.seals(), &key).await.unwrap();
        log.start().await.unwrap();
        let sealer = Sealer::new(
            Arc::clone(&log),
            places.seals(),
            key,
            SealSettings::default(),
            Arc::new(Quiet),
        );
        sealer.shutdown().await.unwrap();
    });
}

/// A JSON Web Key Set of the public key of the Ed25519 key of `seed`, as `seal-keys/` holds it.
fn key_set(places: &'static Places, seed: u8) -> String {
    let key = SealKey::from_pkcs8(&pkcs8(seed)).unwrap();
    let digits = key.kid().strip_prefix("sha256:").unwrap().to_owned();
    let object = ObjectKey::new(&format!("seal-keys/{digits}.json")).unwrap();
    let stored = block_on(async {
        if seed != 9 {
            publish_seal_key(places.seals(), &key).await.unwrap();
        }
        ObjectStore::read(places.seals(), &object)
            .await
            .unwrap()
            .unwrap()
    });
    format!(
        "{{\"keys\": [{}]}}",
        String::from_utf8(stored.bytes).unwrap()
    )
}

fn verify(root: &Path, keys: &str) -> common::Run {
    let config = configuration(root);
    let keys_file = root.join("trusted-keys.json");
    fs::write(&keys_file, keys).unwrap();
    let (config, keys_file) = (config.to_string_lossy(), keys_file.to_string_lossy());
    run_with(
        root,
        &[
            "audit",
            "verify",
            "--config",
            &config,
            "--keys",
            &keys_file,
            "--from",
            "2000-01-01T00:00:00Z",
            "--to",
            "2100-01-01T00:00:00Z",
        ],
        &[],
    )
}

#[test]
fn aud_8_4a_test_cases_4e_and_4d_the_command_over_a_local_installation() {
    let root = root("verify");
    let places = open(&root);
    write_sealed_chain(places);
    let trusted = key_set(places, 9);
    let foreign = key_set(places, 3);
    let intact = verify(&root, &trusted);
    assert_eq!(intact.stdout, "intact\n");
    assert_eq!(intact.status, 0);
    let broken = verify(&root, &foreign);
    assert_eq!(
        broken.stdout,
        "ACC_AUD_INTEGRITY_BROKEN: seal_signature seal 1\n"
    );
    assert_eq!(broken.status, 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn aud_9_9_an_expiry_deletes_in_a_local_durable_place() {
    let root = root("expiry");
    let places = open(&root);
    let written_at = parse_instant("2026-11-25T10:00:00Z").unwrap();
    let log = Arc::new(
        AuditLog::new(
            places.durable(),
            TestClock::new(written_at),
            sealing(Arc::new(SeededRandomness::new(4))),
        )
        .unwrap(),
    );
    block_on(log.start()).unwrap();
    let expiry = Expiry::new(
        places.durable_expiry().unwrap(),
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(
            written_at.unix_nanoseconds() + 3 * 86_400_000_000_000,
        )),
        Arc::clone(&log) as Arc<dyn AuditTrail>,
        log.chain_id().to_string(),
        NonZeroU32::new(1).unwrap(),
        Arc::new(Quiet),
    );
    let round = block_on(expiry.check()).unwrap();
    assert_eq!(round.removed.len(), 1);
    let chain = format!("audit/{}/00000000000000000001.json", log.chain_id());
    let first = ObjectKey::new(&chain).unwrap();
    assert_eq!(
        block_on(ObjectStore::read(places.durable(), &first)).unwrap(),
        None
    );
    let summary = format!("audit-summaries/{}/2026-11-25.json", log.chain_id());
    let summary = ObjectKey::new(&summary).unwrap();
    assert!(
        block_on(ObjectStore::read(places.durable(), &summary))
            .unwrap()
            .is_some()
    );
    let range =
        AuditRange::new(written_at, parse_instant("2026-11-30T00:00:00Z").unwrap()).unwrap();
    let keys = accipiter_audit::SealKeySet::default();
    let verification = block_on(accipiter_audit::verify_places(
        places.durable(),
        places.seals(),
        &keys,
        &range,
    ))
    .unwrap();
    assert_eq!(verification.discrepancy, None);
    let _ = fs::remove_dir_all(root);
}
