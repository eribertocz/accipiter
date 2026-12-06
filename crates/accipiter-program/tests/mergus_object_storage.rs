//! Reading a publication from a Mergus catalog on a real S3-compatible server, not an in-memory
//! fake (SES-6.2, SES-6.6, TST-3.6): the pointer, the example manifest Mergus publishes and the
//! catalog documents of a Menura conformance model (TST-3.5) are written to the bucket
//! `mergus-catalog`, then read back through `accipiter-storage` with read-only use.
//!
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the bucket. The server is reached at `ACCIPITER_TEST_S3_ENDPOINT`, with the
//! credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. The
//! upstream data comes from `just upstream`.

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_ports::{Clock, SystemClock, SystemRandomness};
use accipiter_session::{AdoptionFailure, MergusEnvironment, Publications, read_publication};
use accipiter_storage::mergus::{CatalogLocation, MergusCatalog};
use accipiter_storage::places::{S3Endpoint, Transport};
use accipiter_storage::s3::{BucketAddress, PutCondition, PutOutcome, S3Bucket};
use accipiter_storage::secrets::{S3Credentials, SecretName, SecretsDirectory};

/// The bucket the `object-storage` job creates for the Mergus catalog.
const CATALOG_BUCKET: &str = "mergus-catalog";

const MERGUS_COMMIT: &str = "d69708fd3ab479961c95923de346d6f1cbad10ba";
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";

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

fn upstream(project: &str, commit: &str, path: &str) -> Vec<u8> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream")
        .join(project)
        .join(commit)
        .join(path);
    fs::read(&file).unwrap_or_else(|_| panic!("{} is absent: run `just upstream`", file.display()))
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// The credentials of the server, read as Accipiter reads `mergus.credentials`.
fn credentials(root: &Path) -> S3Credentials {
    let directory = root.join("secrets");
    fs::create_dir_all(&directory).unwrap();
    restrict(&directory, 0o700);
    let file = directory.join("mergus_catalog_read");
    fs::write(
        &file,
        format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
        ),
    )
    .unwrap();
    restrict(&file, 0o600);
    SecretsDirectory::open(directory)
        .unwrap()
        .s3_credentials(&SecretName::new("mergus_catalog_read").unwrap())
        .unwrap()
}

fn endpoint() -> S3Endpoint {
    S3Endpoint::new(
        &variable("ACCIPITER_TEST_S3_ENDPOINT"),
        "us-east-1",
        true,
        Transport::DevelopmentAllowsHttp,
    )
    .unwrap()
}

/// Publishes, as Mergus would, the example manifest under `prefix` in the catalog bucket.
fn publish(writer: &S3Bucket, prefix: &str) -> String {
    let manifest = upstream(
        "mergus",
        MERGUS_COMMIT,
        "schemas/mergus_manifest/v1/valid/first_manifest.json",
    );
    let value: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let id = value["manifest_id"].as_str().unwrap().to_owned();
    let model = "conformance/models/cat-state-valid-001";
    let objects = [
        (
            "ducklake%3Aprod/schema/42.json".to_owned(),
            upstream(
                "menura",
                MENURA_COMMIT,
                &format!("{model}/catalog-schema.json"),
            ),
        ),
        (
            "ducklake%3Aprod/state/42.json".to_owned(),
            upstream(
                "menura",
                MENURA_COMMIT,
                &format!("{model}/catalog-state.json"),
            ),
        ),
        (format!("manifests/{id}.json"), manifest),
        (
            "envs/prod/latest".to_owned(),
            format!(r#"{{"manifest_id":"{id}","moved_at":"2026-11-29T12:00:01.000Z"}}"#)
                .into_bytes(),
        ),
    ];
    for (key, bytes) in objects {
        let written = block_on(writer.put(&format!("{prefix}/{key}"), bytes, PutCondition::None));
        assert!(matches!(written, Ok(PutOutcome::Written(_))), "{key}");
    }
    id
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ses_6_2_a_publication_is_read_from_the_mergus_catalog_on_object_storage() {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let run = accipiter_ports::generate_request_id(clock.as_ref(), &SystemRandomness::new())
        .unwrap()
        .to_string();
    let root = std::env::temp_dir().join(format!("accipiter-mergus-object-storage-{run}"));
    let endpoint = endpoint();
    let address = BucketAddress {
        endpoint: endpoint.endpoint(),
        region: endpoint.region(),
        path_style: true,
        bucket: CATALOG_BUCKET,
        allow_http: true,
    };
    let writer = S3Bucket::new(&address, credentials(&root), Arc::clone(&clock)).unwrap();
    let prefix = format!("runs/{run}/catalog");
    let id = publish(&writer, &prefix);

    let location = CatalogLocation::from_url(&format!("s3://{CATALOG_BUCKET}/{prefix}/")).unwrap();
    let catalog =
        MergusCatalog::new(location, &endpoint, credentials(&root), Arc::clone(&clock)).unwrap();
    let prod = MergusEnvironment::new("prod").unwrap();
    let publication = block_on(read_publication(&catalog, &prod)).unwrap();
    assert_eq!(publication.manifest_id.as_str(), id);
    let mut publications = Publications::new();
    publications.adopt(publication, clock.now_utc());
    assert_eq!(publications.adoptions().len(), 1);
    assert!(publications.state().require().is_ok());

    let staging = MergusEnvironment::new("staging").unwrap();
    let missing = block_on(read_publication(&catalog, &staging));
    assert_eq!(missing, Err(AdoptionFailure::PointerMissing));
    let _ = fs::remove_dir_all(root);
}
