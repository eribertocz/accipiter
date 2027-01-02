//! A test implementation of the storage interface, invented keys and inputs, and the checks of
//! a receipt JWS.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_contracts::documents::receipt::Dialect;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, StoreError, StoredObject, TableHealth,
    TableVersion, TestClock, UtcTimestamp, Version,
};
use accipiter_receipt::fingerprint::{Column, FingerprintAccumulator, LogicalType};
use accipiter_receipt::{
    ColumnMeaning, EngineVersion, Publication, ReceiptInputs, ReceiptKey, StartRecord, TableRead,
};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde_json::Value;

/// 2026-11-28T12:00:03.120000999Z, in nanoseconds since the Unix epoch.
pub const COMPUTED_AT: i128 = 1_795_867_203_120_000_999;
/// 2026-11-28T12:07:41.002000Z.
pub const DELIVERED_AT: i128 = 1_795_867_661_002_000_000;

pub const REQUEST_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

/// The `readable_until` of the publication of [`inputs`]: 2026-12-05T06:00:00Z.
pub const READABLE_UNTIL: i128 = 1_796_450_400_000_000_000;
/// The end of the audit retention of [`inputs`]: 2031-11-27T00:00:00Z, the start of the period
/// of 2026-11-28 plus 1825 days.
pub const RETENTION_ENDS_AT: i128 = 1_953_504_000_000_000_000;

/// A healthy table read of the logical name `name`, with the version `version`, or live.
pub fn table(name: &str, version: Option<&str>) -> TableRead {
    TableRead {
        table: text(name),
        version: TableVersion::from_manifest(false, version.map(str::to_owned)),
        data_as_of: None,
        fresh: None,
        health: TableHealth::Healthy,
    }
}

/// The private key of RFC 8032, section 7.1, test 1, and its public key in base64url
/// (RFC 8037, appendix A).
pub const FIRST_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
pub const FIRST_X: &str = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
/// Its RFC 7638 thumbprint (RFC 8037, appendix A.3).
pub const FIRST_KID: &str = "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k";

/// The private key of RFC 8032, section 7.1, test 2.
pub const SECOND_SEED: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";

pub fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// The PKCS#8 v1 document of the Ed25519 private key `seed` (RFC 8410, section 7).
pub fn pkcs8(seed: &str) -> Vec<u8> {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend(hex(seed));
    document
}

pub fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(text.get(index..index + 2).unwrap(), 16).unwrap())
        .collect()
}

pub fn key(seed: &str) -> ReceiptKey {
    ReceiptKey::from_pkcs8(&pkcs8(seed)).unwrap()
}

pub fn at(unix_nanoseconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds)
}

pub fn clock(unix_nanoseconds: i128) -> TestClock {
    TestClock::new(at(unix_nanoseconds))
}

pub fn text<T: TryFrom<String>>(value: &str) -> T
where
    T::Error: std::fmt::Debug,
{
    T::try_from(value.to_owned()).unwrap()
}

/// Invented inputs of a result of two rows over the versioned logical tables `sales` and
/// `customers`, without a session.
pub fn inputs() -> ReceiptInputs {
    let columns = [Column {
        name: "energy_kwh".to_owned(),
        logical_type: LogicalType::Boolean,
        nullable: false,
    }];
    let fingerprint = FingerprintAccumulator::new(&columns).unwrap().finish();
    ReceiptInputs {
        request_id: RequestId::parse(REQUEST_ID).unwrap(),
        session: None,
        computed_at: at(COMPUTED_AT),
        delivered_at: at(DELIVERED_AT),
        cache: false,
        model: text("mh-4f2a"),
        publication: Publication {
            manifest_id: text("m-2026-11-28-01"),
            published_at: text("2026-11-28T06:00:00Z"),
            readable_until: at(READABLE_UNTIL),
        },
        tables_read: vec![table("sales", Some("t-2")), table("customers", Some("t-7"))],
        reference_time: text("2026-11-28T08:00:00.000000-04:00"),
        time_zone: text("America/La_Paz"),
        columns: vec![ColumnMeaning {
            name: text("energy_kwh"),
            label: "Billed energy".to_owned(),
            description: "Energy billed in the period".to_owned(),
        }],
        rows: 2,
        fingerprint,
        page_fingerprint: None,
        engine: EngineVersion {
            dialect: serde_json::from_str::<Dialect>(r#""duckdb""#).unwrap(),
            version: text("1.4.2"),
        },
        start_record: StartRecord {
            chain_id: text("0193a1b0-1111-7222-8333-444455556666"),
            seq: NonZeroU64::new(48_213).unwrap(),
            hash: text("sha256:abababababababababababababababababababababababababababababababab"),
        },
        retention_ends_at: at(RETENTION_ENDS_AT),
    }
}

/// An in-memory place that honors "only if absent", and that a test can take down.
#[derive(Default)]
pub struct MemoryStore {
    pub objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub down: AtomicBool,
}

impl MemoryStore {
    fn available(&self) -> Result<(), StoreError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }

    pub fn object(&self, key: &str) -> Option<Vec<u8>> {
        let key = ObjectKey::new(key).unwrap();
        self.objects.lock().unwrap().get(&key).cloned()
    }

    pub fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap();
        objects.keys().map(|key| key.as_str().to_owned()).collect()
    }
}

/// The store, shared between the signer and the test.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<MemoryStore>);

impl ObjectStore for Shared {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let written = self.0.available().map(|()| {
            let mut objects = self.0.objects.lock().unwrap();
            if objects.contains_key(key) {
                return ConditionalWrite::Rejected;
            }
            objects.insert(key.clone(), bytes);
            ConditionalWrite::Written(Version::new(None, None))
        });
        ready(written)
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
        let found = self.0.available().map(|()| {
            let objects = self.0.objects.lock().unwrap();
            objects.get(key).map(|bytes| StoredObject {
                bytes: bytes.clone(),
                version: Version::new(None, None),
            })
        });
        ready(found)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let listed = self.0.available().map(|()| {
            let objects = self.0.objects.lock().unwrap();
            objects
                .iter()
                .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
                .map(|(key, bytes)| ObjectEntry {
                    key: key.clone(),
                    size: bytes.len() as u64,
                })
                .collect()
        });
        ready(listed)
    }
}

/// Decodes base64url without padding.
pub fn decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bits = 0_u32;
    let mut count = 0;
    let mut bytes = Vec::new();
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

/// The three parts of a compact JWS, after checking its signature with the public key `x`: the
/// header and the payload as JSON, and the payload bytes.
pub fn open(signed: &SignedReceipt, x: &str) -> (Value, Value, Vec<u8>) {
    let parts: Vec<&str> = signed.as_str().split('.').collect();
    assert_eq!(parts.len(), 3);
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    UnparsedPublicKey::new(&ED25519, decode(x))
        .verify(signing_input.as_bytes(), &decode(parts[2]))
        .expect("the signature verifies with the published key");
    let payload = decode(parts[1]);
    (
        serde_json::from_slice(&decode(parts[0])).unwrap(),
        serde_json::from_slice(&payload).unwrap(),
        payload,
    )
}
