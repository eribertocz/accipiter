//! Reading a publication from a Mergus catalog on a real S3-compatible server, not an in-memory
//! fake (SES-6.2, SES-6.6, TST-3.6): the pointer, the example manifest Mergus publishes and the
//! catalog documents of a Menura conformance model (TST-3.5) are written to the bucket
//! `mergus-catalog`, then read back through `accipiter-storage` with read-only use. Two replicas
//! then adopt the same publication into the list of adoptions in the bucket `accipiter-durable`
//! and both restart (test case 4 of `spec/behavior/session/publications.md`).
//!
//! The tests need the server running, so they are ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the buckets. Each run uses an environment of its own, so runs share no entry. The server is reached at `ACCIPITER_TEST_S3_ENDPOINT`, with the
//! credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. The
//! upstream data comes from `just upstream`.

#![cfg(test)]

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_ports::{
    AdoptedPublications, Clock, ManifestId, ObjectKey, ObjectStore, SystemClock, SystemRandomness,
    TestClock, UtcTimestamp,
};
use accipiter_session::{
    AdoptionFailure, AdoptionList, MergusEnvironment, Publications, read_publication,
};
use accipiter_storage::mergus::{CatalogLocation, MergusCatalog};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, Place, PlaceDeclaration, PlaceLocation, Places,
    S3Endpoint, StorageDeclaration, Transport,
};
use accipiter_storage::s3::{BucketAddress, PutCondition, PutOutcome, S3Bucket};
use accipiter_storage::secrets::{S3Credentials, SecretReader, SecretReference};

/// The bucket the `object-storage` job creates for the Mergus catalog.
const CATALOG_BUCKET: &str = "mergus-catalog";

/// The buckets the `object-storage` job creates for the durable and work places.
const DURABLE_BUCKET: &str = "accipiter-durable";
const WORK_BUCKET: &str = "accipiter-work";

const MERGUS_COMMIT: &str = "c0279481571c0c95d87bc5159cd49ab878b48c78";
const MENURA_COMMIT: &str = "04a916933bbbce2856a49359893b8e0d786353f8";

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

/// A secrets directory under `root` with the credentials of the server, as `mergus_catalog_read`
/// and as `storage`.
fn secrets(root: &Path) -> SecretReader {
    let directory = root.join("secrets");
    fs::create_dir_all(&directory).unwrap();
    restrict(&directory, 0o700);
    for name in ["mergus_catalog_read", "storage"] {
        let file = directory.join(name);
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
    }
    SecretReader::open(directory).unwrap()
}

/// The credentials of the server, read as Accipiter reads `mergus.credentials`.
fn credentials(root: &Path) -> S3Credentials {
    secrets(root)
        .s3_credentials(&SecretReference::named("mergus_catalog_read").unwrap())
        .unwrap()
}

fn local_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// The places of one replica under `root`: the durable and work places in the real buckets, the
/// others local.
fn places(root: &Path) -> Places {
    let max_bytes = MaxBytes::new(1 << 24).unwrap();
    let bucket = |name: &str| PlaceDeclaration {
        location: PlaceLocation::S3 {
            bucket: BucketName::new(name).unwrap(),
            credentials: SecretReference::named("storage").unwrap(),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: Some(endpoint()),
        durable: bucket(DURABLE_BUCKET),
        durable_expiry: None,
        seals: PlaceDeclaration {
            location: PlaceLocation::Local {
                path: local_directory(root, "seals"),
            },
            max_bytes,
        },
        work: bucket(WORK_BUCKET),
        local_temporary: LocalDeclaration {
            path: local_directory(root, "local_temp"),
            max_bytes,
        },
        seals_copy: None,
    };
    block_on(Places::open(
        &declaration,
        &secrets(root),
        Arc::new(SystemClock::new()),
    ))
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

/// Publishes, as Mergus would, the example manifest under `prefix` in the catalog bucket, in the
/// environment `environment`.
fn publish(writer: &S3Bucket, prefix: &str, environment: &str) -> String {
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
            format!("envs/{environment}/latest"),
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
    let id = publish(&writer, &prefix, "prod");

    let location = CatalogLocation::from_url(&format!("s3://{CATALOG_BUCKET}/{prefix}/")).unwrap();
    let catalog =
        MergusCatalog::new(location, &endpoint, credentials(&root), Arc::clone(&clock)).unwrap();
    let prod = MergusEnvironment::new("prod").unwrap();
    let publication = block_on(read_publication(&catalog, &prod)).unwrap();
    assert_eq!(publication.manifest_id.as_str(), id);
    let publications = Publications::new();
    publications.adopt(publication, clock.now_utc());
    assert!(publications.state().require().is_ok());

    let staging = MergusEnvironment::new("staging").unwrap();
    let missing = block_on(read_publication(&catalog, &staging));
    assert_eq!(missing, Err(AdoptionFailure::PointerMissing));
    let _ = fs::remove_dir_all(root);
}

/// The catalog under `prefix` in the catalog bucket, as a replica opens it.
fn catalog(root: &Path, prefix: &str) -> MergusCatalog {
    let location = CatalogLocation::from_url(&format!("s3://{CATALOG_BUCKET}/{prefix}/")).unwrap();
    MergusCatalog::new(
        location,
        &endpoint(),
        credentials(root),
        Arc::new(SystemClock::new()),
    )
    .unwrap()
}

/// One run of the adoption test: its own catalog prefix and environment, so runs share nothing.
struct Run {
    root: PathBuf,
    prefix: String,
    environment: MergusEnvironment,
    manifest_id: ManifestId,
}

impl Run {
    /// Publishes the example manifest in an environment of its own.
    fn publish(system: &Arc<dyn Clock>) -> Self {
        let run = accipiter_ports::generate_request_id(system.as_ref(), &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-adoptions-object-storage-{run}"));
        let endpoint = endpoint();
        let address = BucketAddress {
            endpoint: endpoint.endpoint(),
            region: endpoint.region(),
            path_style: true,
            bucket: CATALOG_BUCKET,
            allow_http: true,
        };
        let writer = S3Bucket::new(&address, credentials(&root), Arc::clone(system)).unwrap();
        let prefix = format!("runs/{run}/catalog");
        let environment = format!("run-{run}");
        let id = publish(&writer, &prefix, &environment);
        Self {
            root,
            prefix,
            environment: MergusEnvironment::new(&environment).unwrap(),
            manifest_id: ManifestId::new(&id).unwrap(),
        }
    }

    /// The list of adoptions of the replica `name`, over places of its own, opened once: its
    /// local seals place is locked while it is open (OPS-2.9).
    fn replica(&self, name: &str) -> AdoptionList<&'static Place, MergusCatalog> {
        self.replica_with_places(name).0
    }

    /// [`Self::replica`] and the places it is over.
    fn replica_with_places(
        &self,
        name: &str,
    ) -> (AdoptionList<&'static Place, MergusCatalog>, &'static Places) {
        let directory = self.root.join(name);
        let places: &'static Places = Box::leak(Box::new(places(&directory)));
        let list = AdoptionList::new(
            places.durable(),
            catalog(&directory, &self.prefix),
            self.environment.clone(),
        );
        (list, places)
    }

    /// Adopts the publication the pointer names on `list` at `at`, and answers the `adopted_at`
    /// of the publication offered.
    fn adopt(&self, list: &AdoptionList<&Place, MergusCatalog>, at: UtcTimestamp) -> UtcTimestamp {
        let publication = block_on(read_publication(list.catalog(), &self.environment)).unwrap();
        let entry = block_on(list.record(&publication, at)).unwrap();
        let publications = Publications::new();
        publications.adopt(publication, entry.adopted_at());
        publications.state().require().unwrap().adopted_at()
    }

    /// Asserts that the replica `name`, just started, finds one object and the publication with
    /// `expected` as its `adopted_at`, by `manifest_id` and by instant.
    fn assert_found_after_restart(&self, name: &str, now: UtcTimestamp, expected: UtcTimestamp) {
        let (restarted, places) = self.replica_with_places(name);
        let folder = ObjectKey::new(&format!("adoptions/{}", self.environment.as_str())).unwrap();
        let listed = block_on(places.durable().list(Some(&folder))).unwrap();
        let keys: Vec<&str> = listed.iter().map(|object| object.key.as_str()).collect();
        assert_eq!(
            keys,
            [format!("{}/{}.json", folder.as_str(), self.manifest_id)]
        );
        let found = block_on(restarted.by_manifest_id(&self.manifest_id))
            .unwrap()
            .unwrap();
        assert_eq!(found.entry().adopted_at(), expected);
        let found = block_on(restarted.by_instant(now)).unwrap().unwrap();
        assert_eq!(found.entry().manifest_id(), &self.manifest_id);
        assert_eq!(found.publication().adopted_at(), expected);
        let before = UtcTimestamp::from_unix_nanoseconds(expected.unix_nanoseconds() - 1_000);
        assert_eq!(block_on(restarted.by_instant(before)), Ok(None));
        assert_eq!(self.adopt(&restarted, now), expected);
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn ses_6_6_two_replicas_adopt_the_same_publication_then_both_restart() {
    let system: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let run = Run::publish(&system);
    let clock = TestClock::new(system.now_utc());
    let first_at = clock.now_utc();
    let expected = UtcTimestamp::from_unix_nanoseconds(
        first_at.unix_nanoseconds() - first_at.unix_nanoseconds().rem_euclid(1_000),
    );
    let (first, second) = (run.replica("first"), run.replica("second"));
    assert_eq!(run.adopt(&first, first_at), expected);
    clock.advance(std::time::Duration::from_secs(2));
    assert_eq!(run.adopt(&second, clock.now_utc()), expected);
    for name in ["first-restarted", "second-restarted"] {
        run.assert_found_after_restart(name, clock.now_utc(), expected);
    }
    let _ = fs::remove_dir_all(&run.root);
}
