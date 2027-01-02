//! The receipt signing key goes from the secrets directory to the receipt component, which alone
//! signs with it (RCP-1.5, OPS-4.1a), its history lands in a real local durable place, and the
//! receipt component publishes it, with or without an adopted publication (RCP-4.3). A restart
//! with a new key keeps both keys published, and a receipt of each verifies (RCP-4.5, RCP-4.5a).

#![cfg(test)]

use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::receipt::Dialect;
use accipiter_ports::{
    KeyStanding, ReceiptCheck, ReceiptIssuer, SystemClock, TestClock, UtcTimestamp,
};
use accipiter_receipt::fingerprint::{Column, FingerprintAccumulator, LogicalType};
use accipiter_receipt::{
    ColumnMeaning, EngineVersion, Publication, ReceiptComponent, ReceiptInputs, ReceiptKey,
    ReceiptSigner, StartRecord, TableRead, user_receipt,
};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use serde_json::Value;

/// The Ed25519 private key of RFC 8410, section 10.3.
const SIGNING_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp+K06/nwoy/HU++CXqI9EdVhC\n\
-----END PRIVATE KEY-----\n";

/// Another Ed25519 private key, of the seed 0x2a repeated: the key after a rotation.
const ROTATED_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEICoqKioqKioqKioqKioqKioqKioqKioqKioqKioqKioq\n\
-----END PRIVATE KEY-----\n";

/// 2026-11-28T12:00:03.120000Z.
const NOW: i128 = 1_795_867_203_120_000_000;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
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

fn local(path: PathBuf) -> PlaceDeclaration {
    PlaceDeclaration {
        location: PlaceLocation::Local { path },
        max_bytes: MaxBytes::new(1 << 20).unwrap(),
    }
}

fn open_places(root: &Path, secrets: &SecretReader) -> Places {
    let declaration = StorageDeclaration {
        s3: None,
        durable: local(new_directory(root, "durable")),
        durable_expiry: None,
        seals: local(new_directory(root, "seals")),
        work: local(new_directory(root, "work")),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes: MaxBytes::new(1 << 20).unwrap(),
        },
        seals_copy: None,
    };
    block_on(Places::open(
        &declaration,
        secrets,
        Arc::new(SystemClock::new()),
    ))
    .unwrap()
}

fn text<T: TryFrom<String>>(value: &str) -> T
where
    T::Error: std::fmt::Debug,
{
    T::try_from(value.to_owned()).unwrap()
}

/// Invented inputs of an empty result.
fn inputs() -> ReceiptInputs {
    let columns = [Column {
        name: "energy_kwh".to_owned(),
        logical_type: LogicalType::Boolean,
        nullable: false,
    }];
    ReceiptInputs {
        request_id: RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap(),
        session: None,
        computed_at: UtcTimestamp::from_unix_nanoseconds(NOW),
        delivered_at: UtcTimestamp::from_unix_nanoseconds(NOW),
        cache: false,
        model: text("mh-4f2a"),
        publication: Publication {
            manifest_id: text("m-2026-11-28-01"),
            published_at: text("2026-11-28T06:00:00Z"),
            readable_until: UtcTimestamp::from_unix_nanoseconds(NOW),
        },
        tables_read: vec![TableRead {
            table: text("sales"),
            version: accipiter_ports::TableVersion::Live,
            data_as_of: None,
            fresh: None,
            health: accipiter_ports::TableHealth::Healthy,
        }],
        reference_time: text("2026-11-28T08:00:00.000000-04:00"),
        time_zone: text("America/La_Paz"),
        columns: vec![ColumnMeaning {
            name: text("energy_kwh"),
            label: "Billed energy".to_owned(),
            description: String::new(),
        }],
        rows: 0,
        fingerprint: FingerprintAccumulator::new(&columns).unwrap().finish(),
        page_fingerprint: None,
        engine: EngineVersion {
            dialect: serde_json::from_str::<Dialect>(r#""duckdb""#).unwrap(),
            version: text("1.4.2"),
        },
        start_record: StartRecord {
            chain_id: text("c-01"),
            seq: NonZeroU64::MIN,
            hash: text("sha256:abababababababababababababababababababababababababababababababab"),
        },
        retention_ends_at: UtcTimestamp::from_unix_nanoseconds(NOW),
    }
}

/// Decodes base64url without padding.
fn decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let (mut bits, mut count, mut bytes) = (0_u32, 0, Vec::new());
    for symbol in text.bytes() {
        let value = ALPHABET.iter().position(|item| *item == symbol).unwrap();
        bits = (bits << 6) | u32::try_from(value).unwrap();
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).unwrap());
        }
    }
    bytes
}

#[test]
fn rcp_1_5_the_receipt_key_of_the_secrets_directory_signs_in_the_receipt_component() {
    let root = std::env::temp_dir().join(format!("accipiter-receipt-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let secrets_path = new_directory(&root, "secrets");
    let secret = secrets_path.join("accipiter_receipt_key");
    fs::write(&secret, SIGNING_KEY).unwrap();
    restrict(&secret, 0o600);
    let secrets = SecretReader::open(&secrets_path).unwrap();
    let signing_key = secrets
        .signing_key(&SecretReference::named("accipiter_receipt_key").unwrap())
        .unwrap();
    let key = ReceiptKey::from_pkcs8(signing_key.pkcs8()).unwrap();
    let public_key = signing_key.public_key().to_vec();
    drop(signing_key);

    let places = open_places(&root, &secrets);
    let signer = ReceiptSigner::new(
        key,
        places.durable(),
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)),
    );
    block_on(signer.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let key_set: Value = serde_json::from_str(&block_on(signer.key_set()).unwrap()).unwrap();
    let published = &key_set["keys"][0];
    assert_eq!(published["kid"], signer.kid());
    assert_eq!(decode(published["x"].as_str().unwrap()), public_key);
    assert_eq!(
        published["accipiter_signs_from"],
        "2026-11-28T12:00:03.120000Z"
    );
    assert!(
        root.join("durable/receipt-keys")
            .join(format!("{}.json", signer.kid()))
            .is_file()
    );
    let _ = fs::remove_dir_all(root);
}

/// A new secrets directory under `root` that holds the receipt key, and the places of the
/// replica.
fn secrets_and_places(root: &Path) -> (SecretReader, Places) {
    let secrets_path = new_directory(root, "secrets");
    let secret = secrets_path.join("accipiter_receipt_key");
    fs::write(&secret, SIGNING_KEY).unwrap();
    restrict(&secret, 0o600);
    let secrets = SecretReader::open(&secrets_path).unwrap();
    let places = open_places(root, &secrets);
    (secrets, places)
}

/// The receipt key, read from `secrets` as the program reads it.
fn receipt_key(secrets: &SecretReader) -> ReceiptKey {
    let signing_key = secrets
        .signing_key(&SecretReference::named("accipiter_receipt_key").unwrap())
        .unwrap();
    ReceiptKey::from_pkcs8(signing_key.pkcs8()).unwrap()
}

fn clock() -> TestClock {
    TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW))
}

#[test]
fn rcp_4_3_the_component_publishes_the_keys_of_the_durable_place() {
    let root = std::env::temp_dir().join(format!("accipiter-key-set-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (secrets, places) = secrets_and_places(&root);
    let key = receipt_key(&secrets);
    let kid = key.kid().to_owned();
    let component = ReceiptComponent::new(ReceiptSigner::new(key, places.durable(), clock()));
    assert_eq!(
        block_on(component.key_set()).as_deref(),
        Ok(r#"{"keys":[]}"#)
    );
    let signer = ReceiptSigner::new(receipt_key(&secrets), places.durable(), clock());
    block_on(signer.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let document = block_on(component.key_set()).unwrap();
    assert_eq!(document, block_on(signer.key_set()).unwrap());
    let key_set: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(key_set["keys"][0]["kid"], kid.as_str());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rcp_4_3_a_durable_place_that_cannot_be_read_answers_the_storage_code() {
    let root = std::env::temp_dir().join(format!("accipiter-key-set-lost-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (secrets, places) = secrets_and_places(&root);
    let key = receipt_key(&secrets);
    let component = ReceiptComponent::new(ReceiptSigner::new(key, places.durable(), clock()));
    fs::remove_dir_all(root.join("durable")).unwrap();
    let failure = block_on(component.key_set()).unwrap_err();
    assert_eq!(failure.code().text(), "ACC_OPS_STORAGE_UNAVAILABLE");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn ops_4_3_each_use_reads_its_own_secret_and_the_receipt_key_signs_only_receipts() {
    let root = std::env::temp_dir().join(format!("accipiter-key-uses-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let secrets_path = new_directory(&root, "secrets");
    for (name, content) in [
        ("accipiter_receipt_key", SIGNING_KEY),
        ("storage_durable", "access-key-id\nsecret-access-key\n"),
        ("company_introspection", "client-secret\n"),
    ] {
        let path = secrets_path.join(name);
        fs::write(&path, content).unwrap();
        restrict(&path, 0o600);
    }
    let secrets = SecretReader::open(&secrets_path).unwrap();
    let name = |text: &str| SecretReference::named(text).unwrap();
    assert!(secrets.signing_key(&name("accipiter_receipt_key")).is_ok());
    assert!(
        secrets
            .s3_credentials(&name("accipiter_receipt_key"))
            .is_err()
    );
    assert!(secrets.password(&name("accipiter_receipt_key")).is_err());
    assert!(secrets.signing_key(&name("storage_durable")).is_err());
    assert!(secrets.signing_key(&name("company_introspection")).is_err());
    let signing_key = secrets.signing_key(&name("accipiter_receipt_key")).unwrap();
    let places = open_places(&root, &secrets);
    let signer = ReceiptSigner::new(
        ReceiptKey::from_pkcs8(signing_key.pkcs8()).unwrap(),
        places.durable(),
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)),
    );
    drop(signing_key);
    let receipt = block_on(signer.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let header: Value =
        serde_json::from_slice(&decode(receipt.as_str().split('.').next().unwrap())).unwrap();
    assert_eq!(
        header["typ"], "accipiter-receipt+jws",
        "a receipt, and nothing else"
    );
    let _ = fs::remove_dir_all(root);
}

/// The receipt key of the secrets directory `secrets_path`, written with `pem`, as a restarted
/// replica reads it.
fn key_of(secrets_path: &Path, pem: &str) -> ReceiptKey {
    let secret = secrets_path.join("accipiter_receipt_key");
    fs::write(&secret, pem).unwrap();
    restrict(&secret, 0o600);
    receipt_key(&SecretReader::open(secrets_path).unwrap())
}

#[test]
fn rcp_4_5a_test_case_15_a_restart_with_a_new_key_publishes_both_and_both_verify() {
    let root = std::env::temp_dir().join(format!("accipiter-rotation-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (secrets, places) = secrets_and_places(&root);
    let first = ReceiptSigner::new(receipt_key(&secrets), places.durable(), clock());
    let old = block_on(first.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let rotated_at = NOW + 3_600_000_000_000;
    let at = |instant| TestClock::new(UtcTimestamp::from_unix_nanoseconds(instant));
    let rotated = key_of(&root.join("secrets"), ROTATED_KEY);
    let second = ReceiptSigner::new(rotated, places.durable(), at(rotated_at));
    let later = ReceiptInputs {
        delivered_at: UtcTimestamp::from_unix_nanoseconds(rotated_at),
        ..inputs()
    };
    let new = block_on(second.sign(&user_receipt(later).unwrap())).unwrap();
    let key_set: Value = serde_json::from_str(&block_on(second.key_set()).unwrap()).unwrap();
    let keys = key_set["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0]["kid"], second.kid());
    assert!(keys[0].get("accipiter_signs_until").is_none());
    assert_eq!(keys[1]["kid"], first.kid());
    assert_eq!(
        keys[1]["accipiter_signs_until"],
        "2026-11-28T13:00:03.120000Z"
    );
    let component = ReceiptComponent::new(second);
    for receipt in [&old, &new] {
        let Ok(ReceiptCheck::Valid(valid)) = block_on(component.verify(receipt.as_str())) else {
            panic!("the receipt verifies");
        };
        assert_eq!(valid.standing, KeyStanding::InForce);
    }
    let _ = fs::remove_dir_all(root);
}
