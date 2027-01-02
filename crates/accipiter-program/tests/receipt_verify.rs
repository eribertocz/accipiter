//! `accipiter receipt verify`, offline, over files only and without a token (RCP-6.3, RCP-6.3a;
//! test cases 3, 16 and 17 of `levels-and-functions.md`).

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::receipt::Dialect;
use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, StoreError, StoredObject, TableHealth,
    TableVersion, TestClock, UtcTimestamp, Version,
};
use accipiter_receipt::fingerprint::{
    Column, FingerprintAccumulator, Integer, IntegerBits, LogicalType, Value,
};
use accipiter_receipt::{
    ColumnMeaning, EngineVersion, Publication, ReceiptInputs, ReceiptKey, ReceiptSigner,
    Revocation, StartRecord, TableRead, record_revocations, user_receipt,
};
use arrow::array::{ArrayRef, Int64Array, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::ipc::writer::StreamWriter;
use common::{Scratch, run_in};

/// The private key of RFC 8032, section 7.1, test 1, in PKCS#8 DER.
const PKCS8: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

/// 2026-11-28T12:00:03.120000Z.
const NOW: i128 = 1_795_867_203_120_000_000;

/// An in-memory place that honors "only if absent".
#[derive(Clone, Default)]
struct Memory(Arc<Mutex<BTreeMap<ObjectKey, Vec<u8>>>>);

impl ObjectStore for Memory {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let mut objects = self.0.lock().unwrap();
        let written = if objects.contains_key(key) {
            ConditionalWrite::Rejected
        } else {
            objects.insert(key.clone(), bytes);
            ConditionalWrite::Written(Version::new(None, None))
        };
        ready(Ok(written))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Err(StoreError::Unavailable))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let found = self.0.lock().unwrap().get(key).map(|bytes| StoredObject {
            bytes: bytes.clone(),
            version: Version::new(None, None),
        });
        ready(Ok(found))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let listed = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
            .map(|(key, bytes)| ObjectEntry {
                key: key.clone(),
                size: bytes.len() as u64,
            })
            .collect();
        ready(Ok(listed))
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn text<T: TryFrom<String>>(value: &str) -> T
where
    T::Error: std::fmt::Debug,
{
    T::try_from(value.to_owned()).unwrap()
}

/// The saved result: two zones and their reading counts.
fn result(counts: [i64; 2]) -> Vec<u8> {
    let schema = Schema::new(vec![
        Field::new("zone", DataType::Utf8, false),
        Field::new("reading_count", DataType::Int64, false),
    ]);
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(vec!["North", "South"])),
        Arc::new(Int64Array::from(counts.to_vec())),
    ];
    let batch = RecordBatch::try_new(Arc::new(schema), columns).unwrap();
    let mut writer = StreamWriter::try_new(Vec::new(), &batch.schema()).unwrap();
    writer.write(&batch).unwrap();
    writer.finish().unwrap();
    writer.into_inner().unwrap()
}

/// The fingerprint of the result of [`result`] with `[1250, 7]` (RCP-3).
fn fingerprint() -> accipiter_receipt::fingerprint::ResultFingerprint {
    let columns = [
        Column {
            name: "zone".to_owned(),
            logical_type: LogicalType::Text,
            nullable: false,
        },
        Column {
            name: "reading_count".to_owned(),
            logical_type: LogicalType::Integer {
                bits: IntegerBits::SixtyFour,
                signed: true,
            },
            nullable: false,
        },
    ];
    let mut accumulator = FingerprintAccumulator::new(&columns).unwrap();
    for (zone, count) in [("North", 1250_i64), ("South", 7)] {
        let row = [
            Value::Text(zone.to_owned()),
            Value::Integer(Integer::from(count)),
        ];
        accumulator.add_row(&row).unwrap();
    }
    accumulator.finish()
}

fn inputs() -> ReceiptInputs {
    let at = UtcTimestamp::from_unix_nanoseconds(NOW);
    ReceiptInputs {
        request_id: RequestId::parse("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b").unwrap(),
        session: None,
        computed_at: at,
        delivered_at: at,
        cache: false,
        model: text("mh-4f2a"),
        publication: Publication {
            manifest_id: text("m-2026-11-28-01"),
            published_at: text("2026-11-28T06:00:00Z"),
            readable_until: at,
        },
        tables_read: vec![TableRead {
            table: text("readings"),
            version: TableVersion::from_manifest(false, Some("t-2".to_owned())),
            data_as_of: None,
            fresh: None,
            health: TableHealth::Healthy,
        }],
        reference_time: text("2026-11-28T08:00:00.000000-04:00"),
        time_zone: text("America/La_Paz"),
        columns: ["zone", "reading_count"]
            .into_iter()
            .map(|name| ColumnMeaning {
                name: text(name),
                label: name.to_owned(),
                description: String::new(),
            })
            .collect(),
        rows: 2,
        fingerprint: fingerprint(),
        page_fingerprint: None,
        engine: EngineVersion {
            dialect: serde_json::from_str::<Dialect>(r#""duckdb""#).unwrap(),
            version: text("1.4.2"),
        },
        start_record: StartRecord {
            chain_id: text("0193a1b0-1111-7222-8333-444455556666"),
            seq: NonZeroU64::MIN,
            hash: text("sha256:abababababababababababababababababababababababababababababababab"),
        },
        retention_ends_at: at,
    }
}

/// A scratch directory with the signed receipt, the published keys and the saved result, each
/// as a file; `revoked_from` revokes the key from that instant.
fn files(name: &str, revoked_from: Option<i128>) -> Scratch {
    let store = Memory::default();
    let key = ReceiptKey::from_pkcs8(&PKCS8).unwrap();
    let kid = key.kid().to_owned();
    let signer = ReceiptSigner::new(
        key,
        store.clone(),
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)),
    );
    let receipt = block_on(signer.sign(&user_receipt(inputs()).unwrap())).unwrap();
    if let Some(from) = revoked_from {
        let revocation = Revocation::new(&kid, UtcTimestamp::from_unix_nanoseconds(from)).unwrap();
        block_on(record_revocations(&store, &[revocation])).unwrap();
    }
    let scratch = Scratch::new(name);
    scratch.write("receipt.jws", &format!("{}\n", receipt.as_str()));
    scratch.write("keys.json", &block_on(signer.key_set()).unwrap());
    std::fs::write(scratch.path().join("result.arrows"), result([1250, 7])).unwrap();
    std::fs::write(scratch.path().join("changed.arrows"), result([1250, 8])).unwrap();
    scratch
}

fn verify(scratch: &Scratch, result: Option<&str>) -> common::Run {
    let mut arguments = vec![
        "receipt",
        "verify",
        "--receipt",
        "receipt.jws",
        "--keys",
        "keys.json",
    ];
    arguments.extend(
        result
            .map(|result| ["--result", result])
            .into_iter()
            .flatten(),
    );
    run_in(scratch.path(), &arguments)
}

#[test]
fn rcp_6_3a_test_cases_3_and_16_the_saved_result_and_the_published_keys_verify_offline() {
    let scratch = files("receipt-verify-ok", None);
    let result = verify(&scratch, Some("result.arrows"));
    assert_eq!(
        result.stdout,
        "signature: valid\nkey: in force\nfingerprint: matches\n"
    );
    assert_eq!(result.status, 0);
    let result = verify(&scratch, None);
    assert_eq!(result.stdout, "signature: valid\nkey: in force\n");
    assert_eq!(result.status, 0);
}

#[test]
fn rcp_6_3a_test_case_17_one_row_changed_differs() {
    let scratch = files("receipt-verify-changed", None);
    let result = verify(&scratch, Some("changed.arrows"));
    assert_eq!(
        result.stdout,
        "signature: valid\nkey: in force\nfingerprint: differs\n"
    );
    assert_eq!(result.status, 1);
}

/// The receipt, the published keys and the result are those the release program of 0.10.0 gave.
#[test]
fn rcp_3_4a_a_receipt_of_0_10_0_is_valid_and_its_fingerprint_is_of_another_algorithm() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../accipiter-receipt/tests/fixtures/receipt-0.10.0");
    let scratch = Scratch::new("receipt-verify-earlier");
    for file in ["receipt.jws", "keys.json", "result.arrow"] {
        std::fs::copy(fixtures.join(file), scratch.path().join(file)).unwrap();
    }
    let result = verify(&scratch, Some("result.arrow"));
    assert_eq!(
        result.stdout,
        "signature: valid\nkey: in force\nfingerprint: another algorithm\n"
    );
    assert_eq!(result.status, 1);
    let result = verify(&scratch, None);
    assert_eq!(result.stdout, "signature: valid\nkey: in force\n");
    assert_eq!(result.status, 0);
}

#[test]
fn rcp_6_3a_a_key_revoked_after_the_delivery_prints_revoked_offline() {
    let scratch = files("receipt-verify-revoked", Some(NOW + 1_000_000_000));
    let result = verify(&scratch, None);
    assert_eq!(result.stdout, "signature: valid\nkey: revoked\n");
    assert_eq!(result.status, 1);
}

#[test]
fn rcp_6_3a_a_key_that_had_not_signed_yet_is_not_in_force() {
    let scratch = files("receipt-verify-early", None);
    let keys = std::fs::read_to_string(scratch.path().join("keys.json")).unwrap();
    let later = keys.replace("2026-11-28T12:00:03.120000Z", "2026-11-28T13:00:00.000000Z");
    scratch.write("keys.json", &later);
    let result = verify(&scratch, None);
    assert_eq!(result.stdout, "signature: valid\nkey: not in force\n");
    assert_eq!(result.status, 1);
}

#[test]
fn rcp_6_3a_a_receipt_altered_prints_the_reason_and_no_key() {
    let scratch = files("receipt-verify-altered", None);
    let receipt = std::fs::read_to_string(scratch.path().join("receipt.jws")).unwrap();
    let mut parts: Vec<String> = receipt.trim_end().split('.').map(str::to_owned).collect();
    parts[2] = parts[2].replacen(|symbol: char| symbol != 'A', "A", 1);
    scratch.write("receipt.jws", &parts.join("."));
    let result = verify(&scratch, Some("result.arrows"));
    assert_eq!(result.stdout, "signature: invalid (bad_signature)\n");
    assert_eq!(result.status, 1);
    scratch.write("keys.json", r#"{"keys":[]}"#);
    let result = verify(&scratch, None);
    assert_eq!(result.stdout, "signature: invalid (unknown_key)\n");
    assert_eq!(result.status, 1);
}

#[test]
fn rcp_6_3a_a_file_that_cannot_be_read_names_its_option() {
    let scratch = files("receipt-verify-unreadable", None);
    let cases = [
        ("--receipt", "receipt.jws", "not a receipt"),
        ("--keys", "keys.json", "[1, 2]"),
        ("--result", "result.arrows", "zone,count"),
    ];
    for (option, file, content) in cases {
        let scratch = files(&format!("receipt-verify-unreadable{option}"), None);
        scratch.write(file, content);
        let result = verify(&scratch, Some("result.arrows"));
        assert_eq!(
            result.stdout,
            format!("ACC_RCP_MALFORMED: {option}\n"),
            "{option}"
        );
        assert_eq!(result.status, 1);
    }
    let missing = run_in(
        scratch.path(),
        &[
            "receipt",
            "verify",
            "--receipt",
            "absent.jws",
            "--keys",
            "keys.json",
        ],
    );
    assert_eq!(missing.stdout, "ACC_RCP_MALFORMED: --receipt\n");
    assert_eq!(missing.status, 1);
}
