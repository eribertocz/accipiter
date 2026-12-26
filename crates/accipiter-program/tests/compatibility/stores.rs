//! The real stores of TST-3.6 as the test reads and writes them: the publication it builds by
//! hand in the Mergus catalog bucket (TST-3.5), and the audit chains in the durable bucket.
//!
//! The server is reached at `ACCIPITER_TEST_S3_ENDPOINT`. The durable, work and catalog buckets
//! take `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`; the seals
//! bucket, which shares no credentials with another place (OPS-2.1), takes
//! `ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use accipiter_contracts::documents::audit_record::AuditRecord;
use accipiter_ports::SystemClock;
use accipiter_storage::s3::{BucketAddress, PutCondition, PutOutcome, S3Bucket};
use accipiter_storage::secrets::{SecretReader, SecretReference};
use serde_json::{Value, json};

use super::inputs::Inputs;
use super::lake::{Lake, Publication};
use super::{block_on, variable};

/// The bucket of the Mergus catalog.
pub const CATALOG_BUCKET: &str = "mergus-catalog";

/// The bucket of the durable place.
pub const DURABLE_BUCKET: &str = "accipiter-durable";

/// The bucket of the work place, which holds the shared tier of the cache (CCH-3.2).
pub const WORK_BUCKET: &str = "accipiter-work";

/// The S3 region of the signatures.
pub const REGION: &str = "us-east-1";

/// The credentials of the durable, work and catalog buckets, as a secrets file holds them.
pub fn store_credentials() -> String {
    format!(
        "{}\n{}\n",
        variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
        variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
    )
}

/// The credentials of the seals bucket, as a secrets file holds them.
pub fn seals_credentials() -> String {
    format!(
        "{}\n{}\n",
        variable("ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID"),
        variable("ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY")
    )
}

/// The address of the S3-compatible server.
pub fn endpoint() -> String {
    variable("ACCIPITER_TEST_S3_ENDPOINT")
}

/// The client of `bucket`, with the credentials of the secret `storage` of `secrets`.
pub fn bucket(secrets: &Path, bucket: &str) -> S3Bucket {
    client(secrets, "storage", bucket)
}

/// The client of the seals bucket `bucket`, with the credentials of the secret `storage_seals`.
#[cfg(unix)]
pub fn seals_bucket(secrets: &Path, bucket: &str) -> S3Bucket {
    client(secrets, "storage_seals", bucket)
}

fn client(secrets: &Path, secret: &str, bucket: &str) -> S3Bucket {
    let secrets = SecretReader::open(secrets).unwrap();
    let credentials = secrets
        .s3_credentials(&SecretReference::named(secret).unwrap())
        .unwrap();
    let endpoint = endpoint();
    let address = BucketAddress {
        endpoint: &endpoint,
        region: REGION,
        path_style: true,
        bucket,
        allow_http: true,
    };
    S3Bucket::new(&address, credentials, Arc::new(SystemClock::new())).unwrap()
}

/// Publishes, as Mergus would, `publication` of `lake` under `prefix` of `catalog`, with the
/// catalog documents of the conformance model of `inputs`, then moves the pointer of
/// `environment` to it.
pub fn publish(
    catalog: &S3Bucket,
    [prefix, environment]: [&str; 2],
    inputs: &Inputs,
    lake: &Lake,
    publication: &Publication,
) {
    let id = publication.id;
    let example = std::fs::read(&inputs.manifest).unwrap();
    let manifest = lake.manifest(&example, publication);
    let schema = std::fs::read(inputs.model.join("catalog-schema.json")).unwrap();
    let pointer = json!({"manifest_id": id, "moved_at": "2026-11-29T12:00:01.000Z"});
    let objects = [
        ("ducklake%3Aprod/schema/42.json".to_owned(), schema),
        lake.state(&inputs.model, publication),
        (
            format!("manifests/{id}.json"),
            serde_json::to_vec(&manifest).unwrap(),
        ),
        (
            format!("envs/{environment}/latest"),
            serde_json::to_vec(&pointer).unwrap(),
        ),
    ];
    for (key, bytes) in objects {
        write(catalog, &format!("{prefix}/{key}"), bytes);
    }
}

/// Marks `publication` as withdrawn, as Mergus does before it moves the pointer (MG-REQ-0256).
pub fn mark_withdrawn(
    catalog: &S3Bucket,
    [prefix, environment]: [&str; 2],
    publication: &Publication,
) {
    let marker = format!(
        "{prefix}/envs/{environment}/withdrawn/{}.json",
        publication.id
    );
    write(catalog, &marker, b"{}".to_vec());
}

fn write(bucket: &S3Bucket, key: &str, bytes: Vec<u8>) {
    let written = block_on(bucket.put(key, bytes, PutCondition::None));
    assert!(matches!(written, Ok(PutOutcome::Written(_))), "{key}");
}

/// How many results the shared tier holds in `work` that are encrypted with `key`, the text of its
/// secret: the folder of an entry names its key (CCH-3.2, CCH-4.2a).
pub fn shared_results(work: &S3Bucket, key: &str) -> usize {
    use aws_lc_rs::digest::{SHA256, digest};
    use std::fmt::Write as _;
    let mut named = b"accipiter-cache-key".to_vec();
    named.extend(accipiter_contracts::base64::decode_url(key.trim_end()).unwrap());
    let folder =
        digest(&SHA256, &named).as_ref()[..8]
            .iter()
            .fold("-".to_owned(), |mut text, byte| {
                let _ = write!(text, "{byte:02x}");
                text
            });
    let listed = block_on(work.list("cache/")).unwrap();
    let of_key = |name: &str| name.contains(&format!("{folder}/"));
    listed.iter().filter(|object| of_key(&object.key)).count()
}

/// One audit chain: each object under `audit/<chain_id>/`, by the sequence number of its first
/// record, with its bytes.
pub type Chain = BTreeMap<u64, Vec<u8>>;

/// The records of an audit object: the array of a group, or a single record, as the earlier
/// version writes it, read as a group of one (AUD-6.5).
pub fn records_of(bytes: &[u8]) -> Vec<Value> {
    match serde_json::from_slice(bytes).unwrap() {
        Value::Array(group) => group,
        record => vec![record],
    }
}

/// The audit chain `chain_id` of the durable bucket `durable`.
pub fn chain(durable: &S3Bucket, chain_id: &str) -> Chain {
    let prefix = format!("audit/{chain_id}/");
    let listed = block_on(durable.list(&prefix)).unwrap();
    listed
        .iter()
        .map(|object| {
            let name = object.key.strip_prefix(&prefix).unwrap();
            let seq = name.strip_suffix(".json").unwrap().parse().unwrap();
            let bytes = block_on(durable.get(&object.key)).unwrap().unwrap().bytes;
            (seq, bytes)
        })
        .collect()
}

/// The chain of the record that names `request_id` among the audit records of `durable`.
pub fn chain_naming(durable: &S3Bucket, request_id: &str) -> String {
    let listed = block_on(durable.list("audit/")).unwrap();
    listed
        .iter()
        .rev()
        .find_map(|object| {
            let bytes = block_on(durable.get(&object.key)).unwrap()?.bytes;
            records_of(&bytes).into_iter().find_map(|record| {
                let named = record.to_string().contains(request_id);
                named.then(|| record["chain_id"].as_str().map(str::to_owned))?
            })
        })
        .unwrap_or_else(|| panic!("no audit record names {request_id}"))
}

/// Asserts that every record of `chain` follows the `accipiter.audit_record` contract, its
/// schema included, and sits at its own `chain_id` and `seq`, with no sequence number missing:
/// each object sits at the `seq` of its first record (AUD-6.5).
pub fn assert_records_follow_the_contract(chain_id: &str, chain: &Chain) {
    assert!(!chain.is_empty(), "the chain {chain_id} has records");
    let mut expected = 1_u64;
    for (seq, bytes) in chain {
        assert_eq!(*seq, expected, "the chain {chain_id} has no gap");
        for record in records_of(bytes) {
            let text = record.to_string();
            let record = accipiter_contracts::read_str::<AuditRecord>(&text)
                .unwrap_or_else(|error| panic!("record {expected} of {chain_id}: {error:?}"));
            assert_eq!(record.chain_id.as_str(), chain_id);
            assert_eq!(record.seq.get(), expected);
            expected += 1;
        }
    }
}

/// The phases of the `request` records of `chain` that name `request_id`, in chain order.
pub fn request_phases(chain: &Chain, request_id: &str) -> Vec<String> {
    chain
        .values()
        .flat_map(|bytes| records_of(bytes))
        .filter_map(|record| {
            let named = record.to_string().contains(request_id);
            let phase = record["phase"].as_str().map(str::to_owned);
            (named && record["kind"] == "request").then_some(phase)?
        })
        .collect()
}

/// The bucket of the seals place.
pub const SEALS_BUCKET: &str = "accipiter-seals";

/// The verification of the whole audit log of the durable and seals buckets (AUD-8.3a), with
/// the public seal keys the replicas wrote to `seal-keys/` (AUD-8.3b), read with the secrets
/// `storage` and `storage_seals` of `secrets`.
pub fn verify_audit(secrets: &Path, local_temp: &Path) -> accipiter_core::Verification {
    use accipiter_ports::{AuditRange, parse_instant};
    use accipiter_storage::places::{
        BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceKind, PlaceLocation,
        S3Endpoint, StorageDeclaration, Transport, open_place,
    };
    let place = |bucket: &str, secret: &str| PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::new(bucket).unwrap(),
            credentials: SecretReference::named(secret).unwrap(),
        },
        max_bytes: MaxBytes::new(1 << 30).unwrap(),
    };
    let declaration = StorageDeclaration {
        s3: Some(
            S3Endpoint::new(&endpoint(), REGION, true, Transport::DevelopmentAllowsHttp).unwrap(),
        ),
        durable: place(DURABLE_BUCKET, "storage"),
        durable_expiry: None,
        seals: place(SEALS_BUCKET, "storage_seals"),
        work: place(DURABLE_BUCKET, "storage"),
        local_temporary: LocalDeclaration {
            path: local_temp.to_path_buf(),
            max_bytes: MaxBytes::new(1 << 30).unwrap(),
        },
        seals_copy: None,
    };
    let secrets = SecretReader::open(secrets).unwrap();
    block_on(async {
        let clock: Arc<dyn accipiter_ports::Clock> = Arc::new(SystemClock::new());
        let open = |kind| open_place(kind, &declaration, &secrets, Arc::clone(&clock));
        let durable = open(PlaceKind::Durable).await.unwrap();
        let seals = open(PlaceKind::Seals).await.unwrap();
        let trusted = trusted_keys(&seals).await;
        let range = AuditRange::new(
            parse_instant("2000-01-01T00:00:00Z").unwrap(),
            parse_instant("2100-01-01T00:00:00Z").unwrap(),
        )
        .unwrap();
        accipiter_audit::verify_places(&durable, &seals, &trusted, &range)
            .await
            .unwrap()
    })
}

/// The public seal keys of `seal-keys/` in `seals`, as a key set (AUD-8.3b).
async fn trusted_keys(seals: &accipiter_storage::places::Place) -> accipiter_audit::SealKeySet {
    use accipiter_ports::{ObjectKey, ObjectStore};
    let mut keys = Vec::new();
    let prefix = ObjectKey::new("seal-keys").unwrap();
    for entry in seals.list(Some(&prefix)).await.unwrap() {
        let stored = ObjectStore::read(seals, &entry.key).await.unwrap().unwrap();
        keys.push(serde_json::from_slice::<Value>(&stored.bytes).unwrap());
    }
    let jwks = serde_json::to_vec(&json!({ "keys": keys })).unwrap();
    accipiter_audit::SealKeySet::from_jwks(&jwks).unwrap()
}
