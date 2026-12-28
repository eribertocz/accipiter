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
use super::lake::{Lake, PUBLICATION};
use super::{block_on, variable};

/// The bucket of the Mergus catalog.
pub const CATALOG_BUCKET: &str = "mergus-catalog";

/// The bucket of the durable place.
pub const DURABLE_BUCKET: &str = "accipiter-durable";

/// The bucket of the work place, whose objects are disposable (OPS-2.5).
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
    let secrets = SecretReader::open(secrets).unwrap();
    let credentials = secrets
        .s3_credentials(&SecretReference::named("storage").unwrap())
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

/// Publishes, as Mergus would, the publication of `lake` under `prefix` of `catalog`, with the
/// catalog documents of the conformance model of `inputs`, then moves the pointer of
/// `environment` to it.
pub fn publish(catalog: &S3Bucket, [prefix, environment]: [&str; 2], inputs: &Inputs, lake: &Lake) {
    let id = PUBLICATION;
    let example = std::fs::read(&inputs.manifest).unwrap();
    let manifest = lake.manifest(&example);
    let schema = std::fs::read(inputs.model.join("catalog-schema.json")).unwrap();
    let pointer = json!({"manifest_id": id, "moved_at": "2026-11-29T12:00:01.000Z"});
    let objects = [
        ("ducklake%3Aprod/schema/42.json".to_owned(), schema),
        lake.state(&inputs.model),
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

fn write(bucket: &S3Bucket, key: &str, bytes: Vec<u8>) {
    let written = block_on(bucket.put(key, bytes, PutCondition::None));
    assert!(matches!(written, Ok(PutOutcome::Written(_))), "{key}");
}

/// One audit chain: each object under `audit/<chain_id>/`, by the sequence number of its first
/// record, with its bytes.
pub type Chain = BTreeMap<u64, Vec<u8>>;

/// The records of an audit object, the array of a group (AUD-6.5).
fn records_of(bytes: &[u8]) -> Vec<Value> {
    serde_json::from_slice(bytes).unwrap()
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
