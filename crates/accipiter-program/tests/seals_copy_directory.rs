//! The copy of the seals in a directory that `[storage.seals_copy]` names by its absolute path
//! (ADM-10.15, OPS-2.12): what the copy in object storage is proved to do with in-memory places
//! by `seal_copy.rs` of `accipiter-audit`, over the local places of an installation and with
//! `accipiter audit verify` run as a binary. Only what concerns the credentials of a bucket does
//! not apply: a directory has none (OPS-2.8).

#![cfg(test)]

mod common;
mod patient_audit;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditLog, MasterKey, SealFollower, SealKey, SealRound, SealSettings, Sealer, Sealing,
    SealingMonitor, SystemWait, publish_seal_key,
};
use accipiter_ports::{
    Clock, MonotonicInstant, ObjectKey, ObjectStore, SeededRandomness, SystemRandomness, TestClock,
    UtcTimestamp, parse_instant,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, Place, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretReader;
use common::installation::{Installation, text_of};
use patient_audit::patient_audit;

type Log = AuditLog<&'static Place, Time>;

/// The clock of the log, shared with the test, which moves it.
#[derive(Clone)]
struct Time(Arc<TestClock>);

impl Clock for Time {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.now_monotonic()
    }
}
type Follower = SealFollower<&'static Place, Time, SystemWait, &'static Place, &'static Place>;

/// What accipiter prints of the seal number 2 whose check `kind` failed.
fn broken(kind: &str) -> String {
    format!("ACC_AUD_INTEGRITY_BROKEN: {kind} seal 2\n")
}

struct Quiet;

impl SealingMonitor for Quiet {
    fn sealing_delay(&self, _delay: Duration) {}
    fn seal_delayed(&self) {}
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// The PKCS#8 v1 DER document of an invented Ed25519 key (RFC 8410).
fn seal_key() -> SealKey {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([9; 32]);
    SealKey::from_pkcs8(&document).unwrap()
}

/// Opens the places of the installation under `root`, its copy of the seals included.
fn open(root: &Path) -> &'static Places {
    let max_bytes = MaxBytes::new(1 << 24).unwrap();
    let place = |name: &str| {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        PlaceDeclaration {
            location: PlaceLocation::Local { path },
            max_bytes,
        }
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: place("durable"),
        durable_expiry: None,
        seals: place("seals"),
        work: place("work"),
        local_temporary: LocalDeclaration {
            path: root.join("local_temp"),
            max_bytes,
        },
        seals_copy: Some(place("seals_copy")),
    };
    fs::create_dir_all(root.join("local_temp")).unwrap();
    let secrets = SecretReader::without_directory();
    let clock = Arc::new(TestClock::new(now()));
    let opened = block_on(Places::open(&declaration, &secrets, clock)).unwrap();
    Box::leak(Box::new(opened))
}

/// The time of the computer: `audit verify` compares the age of a seal with it.
fn now() -> UtcTimestamp {
    accipiter_ports::SystemClock::new().now_utc()
}

/// An installation whose configuration names the copy of its seals by its path, and a replica
/// that writes its audit log.
struct Bench {
    installation: Installation,
    places: &'static Places,
    clock: Arc<TestClock>,
    log: Arc<Log>,
    sealer: Sealer<&'static Place, Time, SystemWait, &'static Place>,
    follower: Follower,
}

impl Bench {
    fn new(test: &str, start: UtcTimestamp) -> Self {
        let mut installation = Installation::new(test);
        let copy = text_of(&installation.root().join("seals_copy"));
        let place = format!("\n[storage.seals_copy]\nurl = \"{copy}\"\nmax_bytes = \"20GB\"\n");
        installation.configuration.push_str(&place);
        installation.configure();
        let places = open(installation.root());
        let clock = Arc::new(TestClock::new(start));
        let randomness = Arc::new(SystemRandomness::new());
        let sealing = Sealing::new(MasterKey::new([0x5a; 32]), randomness);
        let log = Arc::new(patient_audit(
            places.durable(),
            Time(Arc::clone(&clock)),
            sealing,
        ));
        block_on(async {
            publish_seal_key(places.seals(), &seal_key()).await.unwrap();
            log.start().await.unwrap();
        });
        let sealer = Sealer::new(
            Arc::clone(&log),
            places.seals(),
            seal_key(),
            SealSettings::default(),
            Arc::new(Quiet),
        );
        let follower = log.seal_follower(
            places.seals(),
            places.seals_copy(),
            Vec::new(),
            Arc::new(SeededRandomness::new(11)),
        );
        Self {
            installation,
            places,
            clock,
            log,
            sealer,
            follower,
        }
    }

    /// Seals once, a minute later, then runs a round of what follows a seal: whether the copy is
    /// complete.
    fn seal_and_follow(&self) -> bool {
        self.clock.advance(Duration::from_secs(60));
        block_on(async {
            let sealed = self.sealer.tick().await;
            assert!(matches!(sealed, Ok(SealRound::Stored(_))));
            self.follower.round().await.copy_complete
        })
    }

    /// The seals in the place `name`, by the name of their files.
    fn seals(&self, name: &str) -> BTreeMap<String, Vec<u8>> {
        let directory = self.installation.root().join(name).join("seals");
        let entries = fs::read_dir(directory).unwrap();
        entries
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                (name, fs::read(&path).unwrap())
            })
            .collect()
    }

    /// What `accipiter audit verify` prints of the seals, without the chain, which is open.
    fn verify(&self) -> String {
        let digits = seal_key().kid().strip_prefix("sha256:").unwrap().to_owned();
        let object = ObjectKey::new(&format!("seal-keys/{digits}.json")).unwrap();
        let stored = block_on(ObjectStore::read(self.places.seals(), &object));
        let key = String::from_utf8(stored.unwrap().unwrap().bytes).unwrap();
        let keys = self.installation.root().join("trusted-keys.json");
        fs::write(&keys, format!("{{\"keys\": [{key}]}}")).unwrap();
        let ended = self.installation.run(&[
            "audit",
            "verify",
            "--config",
            "accipiter.toml",
            "--keys",
            &text_of(&keys),
            "--from",
            "2000-01-01T00:00:00Z",
            "--to",
            "2100-01-01T00:00:00Z",
        ]);
        assert_eq!(ended.stderr, "");
        let open = format!("open {}\n", self.log.chain_id());
        let printed = ended.stdout.strip_prefix(&open);
        printed.unwrap_or(&ended.stdout).to_owned()
    }
}

#[test]
fn adm_10_15_ops_2_12_each_seal_is_copied_to_the_directory_with_the_same_bytes_and_name() {
    let bench = Bench::new("copy-same", parse_instant("2026-11-25T10:00:00Z").unwrap());
    assert!(bench.seal_and_follow());
    assert!(bench.seal_and_follow());
    let copied = bench.seals("seals_copy");
    assert_eq!(copied, bench.seals("seals"));
    assert_eq!(copied.len(), 2);
    assert_eq!(bench.verify(), "intact\n");
}

#[test]
fn adm_10_15_ops_2_12_the_directory_down_for_ten_minutes() {
    let bench = Bench::new("copy-down", parse_instant("2026-11-25T10:00:00Z").unwrap());
    // A file where the directory of the seals goes: nothing can be written below it.
    let in_the_way = bench.installation.root().join("seals_copy/seals");
    fs::write(&in_the_way, "").unwrap();
    for _ in 0..10 {
        assert!(!bench.seal_and_follow());
        assert!(bench.log.is_ready(), "serving and sealing continue");
    }
    assert_eq!(block_on(bench.follower.alarms_open()), (true, false));
    fs::remove_file(&in_the_way).unwrap();
    assert!(bench.seal_and_follow());
    let copied = bench.seals("seals_copy");
    assert_eq!(copied.len(), 11, "every missing seal is copied");
    assert_eq!(copied, bench.seals("seals"));
    assert_eq!(block_on(bench.follower.alarms_open()), (false, false));
}

#[test]
fn adm_10_15_ops_2_12_a_missing_copy_is_a_failure_after_one_interval() {
    for (test, start, expected) in [
        ("copy-young", now(), "intact\n".to_owned()),
        (
            "copy-old",
            parse_instant("2026-11-25T10:00:00Z").unwrap(),
            broken("seal_copy_missing").replace("seal 2", "seal 1"),
        ),
    ] {
        let bench = Bench::new(test, start);
        let in_the_way = bench.installation.root().join("seals_copy/seals");
        fs::write(&in_the_way, "").unwrap();
        assert!(!bench.seal_and_follow());
        fs::remove_file(&in_the_way).unwrap();
        assert_eq!(bench.verify(), expected, "{test}");
    }
}

/// The file of the seal number 2 in the place `name`, once the owner of the computer lifted what
/// the replica protects it with, which differs in each system (OPS-2.11): on Windows, the entry
/// that denies everyone (`S-1-1-0`) writing and deleting it.
fn second_seal(bench: &Bench, name: &str) -> PathBuf {
    let file = bench.installation.root().join(name).join("seals");
    let file = file.join("00000000000000000002.json");
    let path = file.to_str().unwrap();
    let (program, arguments) = if cfg!(windows) {
        ("icacls", vec![path, "/remove:d", "*S-1-1-0"])
    } else if cfg!(target_os = "macos") {
        ("chflags", vec!["nouchg", path])
    } else {
        ("chattr", vec!["-i", path])
    };
    let _ = Command::new(program).args(arguments).output();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "the test changes the invented file as its owner"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
    file
}

#[test]
fn adm_10_15_ops_2_12_a_deleted_seal_is_reported_and_read_from_the_directory() {
    let start = parse_instant("2026-11-25T10:00:00Z").unwrap();
    let bench = Bench::new("copy-deleted", start);
    for _ in 0..3 {
        assert!(bench.seal_and_follow());
    }
    fs::remove_file(second_seal(&bench, "seals")).unwrap();
    assert_eq!(bench.verify(), broken("seal_copy_missing"));
}

#[test]
fn adm_10_15_ops_2_12_a_byte_changed_in_the_directory() {
    let start = parse_instant("2026-11-25T10:00:00Z").unwrap();
    let bench = Bench::new("copy-changed", start);
    for _ in 0..3 {
        assert!(bench.seal_and_follow());
    }
    let file = second_seal(&bench, "seals_copy");
    let mut bytes = fs::read(&file).unwrap();
    bytes[10] ^= 0x01;
    fs::write(&file, bytes).unwrap();
    assert_eq!(bench.verify(), broken("seal_copy_mismatch"));
}
