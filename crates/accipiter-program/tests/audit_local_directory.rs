//! The audit log of an installation on local directories (OPS-2.8): `accipiter audit verify`
//! run as a binary over it (AUD-8.4a, test cases 4d, 4e and 22 of `reading-and-expiry.md`), and an
//! expiry that deletes in the local durable place as the process writes (AUD-9.9), once it
//! verified what it deletes (AUD-9.9a, test case 23).

#![cfg(test)]

mod common;
mod patient_audit;

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use accipiter_audit::{
    AuditLog, AuditMonitor, Expiry, ExpirySeals, MasterKey, SealKey, SealSettings, Sealer, Sealing,
    SealingMonitor, publish_seal_key,
};
use accipiter_core::interfaces::AuditTrail;
use accipiter_ports::{
    ObjectKey, ObjectStore, SeededRandomness, SystemClock, SystemRandomness, TestClock,
    UtcTimestamp, parse_instant,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, Place, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretReader;
use common::run_with;
use patient_audit::patient_audit;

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
    let secrets = SecretReader::open(private_directory(root.join("secrets"))).unwrap();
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
    let log = Arc::new(patient_audit(
        places.durable(),
        SystemClock::new(),
        sealing(Arc::new(SystemRandomness::new())),
    ));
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

/// A monitor that counts the alarms `audit_integrity_broken`.
#[derive(Default)]
struct Counted(AtomicUsize);

impl AuditMonitor for Counted {
    fn integrity_broken(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn expiry_failed(&self) {}
    fn expiry_recovered(&self) {}
}

/// The log of a replica whose clock stays at `now`, once it wrote its start-up record; its chain
/// is drawn from `seed`.
fn log_at(
    places: &'static Places,
    now: UtcTimestamp,
    seed: u64,
) -> Arc<AuditLog<&'static Place, TestClock>> {
    let sealing = sealing(Arc::new(SeededRandomness::new(seed)));
    let log = Arc::new(patient_audit(
        places.durable(),
        TestClock::new(now),
        sealing,
    ));
    block_on(log.start()).unwrap();
    log
}

/// One check of the expiry of the replica of `log` at `now`, keeping one day: the days it removed
/// and how many times it found a chain broken.
fn expire(
    places: &'static Places,
    log: &Arc<AuditLog<&'static Place, TestClock>>,
    now: &str,
) -> (usize, usize) {
    let monitor = Arc::new(Counted::default());
    let expiry = Expiry::new(
        places.durable_expiry().unwrap(),
        ExpirySeals {
            place: places.seals(),
            key: SealKey::from_pkcs8(&pkcs8(9)).unwrap(),
        },
        TestClock::new(parse_instant(now).unwrap()),
        Arc::clone(log) as Arc<dyn AuditTrail>,
        log.chain_id().to_string(),
        NonZeroU32::new(1).unwrap(),
        Arc::clone(&monitor) as Arc<dyn AuditMonitor>,
    );
    let removed = block_on(expiry.check()).unwrap().removed.len();
    (removed, monitor.0.load(Ordering::SeqCst))
}

/// The file of the object `key` of the durable place under `root`.
fn durable_file(root: &Path, key: &str) -> PathBuf {
    root.join("durable").join(key)
}

/// The key of the first group of the chain `chain_id`.
fn first_group(chain_id: &str) -> String {
    format!("audit/{chain_id}/00000000000000000001.json")
}

#[test]
fn aud_9_9_an_expiry_deletes_in_a_local_durable_place() {
    let root = root("expiry");
    let places = open(&root);
    let log = log_at(places, parse_instant("2026-11-25T10:00:00Z").unwrap(), 4);
    assert_eq!(expire(places, &log, "2026-11-28T10:00:00Z"), (1, 0));
    let chain_id = log.chain_id().to_string();
    assert!(!durable_file(&root, &first_group(&chain_id)).exists());
    let summary = format!("audit-summaries/{chain_id}/2026-11-25.json");
    assert!(durable_file(&root, &summary).exists());
    let trusted = key_set(places, 9);
    let intact = verify(&root, &trusted);
    assert_eq!(intact.stdout, format!("open {chain_id}\nintact\n"));
    assert_eq!(intact.status, 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn aud_9_3a_test_case_22_the_command_finds_a_summary_that_is_not_valid() {
    let root = root("summary");
    let places = open(&root);
    let log = log_at(places, parse_instant("2026-11-25T10:00:00Z").unwrap(), 4);
    assert_eq!(expire(places, &log, "2026-11-28T10:00:00Z"), (1, 0));
    let trusted = key_set(places, 9);
    let foreign = key_set(places, 3);
    let chain_id = log.chain_id().to_string();
    let broken = |keys: &str, seq: u64| {
        let run = verify(&root, keys);
        let line = format!("ACC_AUD_INTEGRITY_BROKEN: summary_signature {chain_id} {seq}\n");
        assert_eq!(run.stdout, format!("open {chain_id}\n{line}"));
        assert_eq!(run.status, 1);
    };
    broken(&foreign, 1);
    let file = durable_file(
        &root,
        &format!("audit-summaries/{chain_id}/2026-11-25.json"),
    );
    let valid = fs::read_to_string(&file).unwrap();
    fs::write(&file, valid.replace("\"last_seq\":1", "\"last_seq\":2")).unwrap();
    broken(&trusted, 2);
    let mut unsigned: serde_json::Value = serde_json::from_str(&valid).unwrap();
    unsigned.as_object_mut().unwrap().remove("signature");
    fs::write(&file, unsigned.to_string()).unwrap();
    broken(&trusted, 1);
    fs::write(&file, "").unwrap();
    broken(&trusted, 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn aud_9_9a_test_case_23_a_changed_chain_is_kept_whole_and_the_command_names_it() {
    let root = root("kept");
    let places = open(&root);
    let written_at = parse_instant("2026-11-25T10:00:00Z").unwrap();
    let changed = log_at(places, written_at, 4).chain_id().to_string();
    let log = log_at(places, written_at, 5);
    let own = log.chain_id().to_string();
    let file = durable_file(&root, &first_group(&changed));
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replacen("\"seq\":1", "\"seq\":1,\"x\":1", 1)).unwrap();
    let key = durable_file(&root, "audit-keys/2026-11-25.json");
    fs::create_dir_all(key.parent().unwrap()).unwrap();
    fs::write(&key, "{}").unwrap();
    assert_eq!(expire(places, &log, "2026-11-28T10:00:00Z"), (0, 1));
    assert!(file.exists() && key.exists());
    assert!(!durable_file(&root, &format!("audit-summaries/{changed}")).exists());
    assert!(!durable_file(&root, &first_group(&own)).exists());
    let trusted = key_set(places, 9);
    let run = verify(&root, &trusted);
    let line = format!("ACC_AUD_INTEGRITY_BROKEN: record_hash {changed} 1\n");
    assert!(run.stdout.ends_with(&line), "{}", run.stdout);
    assert_eq!(run.status, 1);
    fs::write(&file, text).unwrap();
    assert_eq!(expire(places, &log, "2026-11-28T10:00:00Z"), (1, 0));
    assert!(!file.exists() && !key.exists());
    assert_eq!(verify(&root, &trusted).status, 0);
    let _ = fs::remove_dir_all(root);
}

/// The one chain of the durable place under `root`, and the files of its groups with their
/// records.
fn stored_chain(root: &Path) -> (String, Vec<(PathBuf, Vec<serde_json::Value>)>) {
    let chain = fs::read_dir(root.join("durable/audit")).unwrap().next();
    let chain = chain.unwrap().unwrap().path();
    let mut groups: Vec<_> = fs::read_dir(&chain)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let records = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            (path, records)
        })
        .collect();
    groups.sort_by(|(one, _), (other, _)| one.cmp(other));
    let name = chain.file_name().unwrap().to_string_lossy().into_owned();
    (name, groups)
}

/// Writes `records` as the group in `file`, or removes it when there are none.
fn rewrite_group(file: &Path, records: &[serde_json::Value]) {
    if records.is_empty() {
        fs::remove_file(file).unwrap();
    } else {
        fs::write(file, serde_json::to_vec(records).unwrap()).unwrap();
    }
}

#[test]
fn aud_9_3a_test_case_22_the_command_answers_the_same_whatever_the_chain_holds() {
    for case in ["first", "altered", "erased"] {
        let root = root(&format!("unsigned-{case}"));
        let places = open(&root);
        write_sealed_chain(places);
        let trusted = key_set(places, 9);
        let (chain_id, groups) = stored_chain(&root);
        let records: Vec<_> = groups.iter().flat_map(|(_, records)| records).collect();
        let last = if case == "erased" { records.len() } else { 1 };
        let summary = serde_json::json!({
            "chain_id": chain_id, "period": "2026-11-25", "first_seq": 1,
            "last_seq": last, "last_hash": records[last - 1]["hash"],
        });
        for (file, records) in &groups {
            let mut records = records.clone();
            match case {
                "first" => records.retain(|record| record["seq"] != 1),
                "altered" => records
                    .iter_mut()
                    .filter(|record| record["seq"] == 1)
                    .for_each(|record| record["door"] = "mcp".into()),
                _ => records.clear(),
            }
            rewrite_group(file, &records);
        }
        let file = durable_file(
            &root,
            &format!("audit-summaries/{chain_id}/2026-11-25.json"),
        );
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, summary.to_string()).unwrap();
        let run = verify(&root, &trusted);
        let line = format!("ACC_AUD_INTEGRITY_BROKEN: summary_signature {chain_id} {last}\n");
        assert_eq!((run.stdout, run.status), (line, 1), "{case}");
        let _ = fs::remove_dir_all(root);
    }
}

#[test]
fn aud_9_9a_test_case_23_records_whose_hash_is_not_their_own_are_kept_and_named() {
    let root = root("own-hash");
    let places = open(&root);
    write_sealed_chain(places);
    let trusted = key_set(places, 9);
    let (chain_id, groups) = stored_chain(&root);
    for (file, records) in &groups {
        let mut records = records.clone();
        for record in &mut records {
            record["time"] = "2026-11-20T10:00:00.000000Z".into();
        }
        rewrite_group(file, &records);
    }
    let changed = stored_chain(&root);
    let now = "2026-11-28T10:00:00Z";
    let log = log_at(places, parse_instant(now).unwrap(), 5);
    assert_eq!(expire(places, &log, now), (0, 1));
    for (file, records) in &changed.1 {
        let kept: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!(&kept, records);
    }
    assert!(!durable_file(&root, "audit-summaries").exists());
    let run = verify(&root, &trusted);
    let line = format!("ACC_AUD_INTEGRITY_BROKEN: record_hash {chain_id} 1\n");
    assert!(run.stdout.ends_with(&line), "{}", run.stdout);
    assert_eq!(run.status, 1);
    let _ = fs::remove_dir_all(root);
}
