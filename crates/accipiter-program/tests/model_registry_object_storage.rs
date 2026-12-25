//! The model registry against a real S3-compatible server, not an in-memory fake (TST-3.6): the
//! versions and the active-model pointer written by `accipiter-semantic` through the durable
//! place of `accipiter-storage`, with its conditional writes (ADM-3.1, ADM-3.2, ADM-3.5,
//! OPS-2.3).
//!
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`, which the `object-storage` job of CI calls after it starts the server
//! and creates the bucket `accipiter-durable`. The server is reached at
//! `ACCIPITER_TEST_S3_ENDPOINT`, with the credentials `ACCIPITER_TEST_S3_ACCESS_KEY_ID` and
//! `ACCIPITER_TEST_S3_SECRET_ACCESS_KEY`. The models are the conformance models of Menura at
//! the commit of TEC-3 (TST-3.5). Each run writes under its own prefix of the bucket, so runs do
//! not share a pointer.

#![cfg(test)]

use std::fs;
use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use accipiter_ports::{
    Administrator, AdoptedPublication, CatalogDocuments, ConditionalWrite, IssuerId, ManifestId,
    ModelRegistry, ModelRegistryError, ModelVersion, ObjectEntry, ObjectKey, ObjectStore,
    PublicationState, Registration, StoreError, StoredObject, Subject, SystemClock,
    SystemRandomness, TestClock, UtcTimestamp, Version, generate_request_id,
};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_storage::places::{
    BucketName, LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, S3Endpoint,
    StorageDeclaration, Transport,
};
use accipiter_storage::secrets::{SecretReader, SecretReference};

/// The bucket the `object-storage` job creates for the durable place.
const DURABLE_BUCKET: &str = "accipiter-durable";

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "1f5b3a1a2206236c17aa5cbde71cf989d674043c";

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

/// The places of one replica: the durable place in the real bucket, the others local.
/// The secrets directory of a replica under `root`, with the credentials of the durable bucket.
fn durable_secrets(root: &Path) -> SecretReader {
    let secrets = new_directory(root, "secrets");
    let credentials = secrets.join("storage_durable");
    fs::write(
        &credentials,
        format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
        ),
    )
    .unwrap();
    restrict(&credentials, 0o600);
    SecretReader::open(secrets).unwrap()
}

fn open_replica(root: &Path) -> Places {
    let secrets = durable_secrets(root);
    let max_bytes = MaxBytes::new(1 << 24).unwrap();
    let local = |place: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(root, place),
        },
        max_bytes,
    };
    let declaration = StorageDeclaration {
        s3: Some(
            S3Endpoint::new(
                &variable("ACCIPITER_TEST_S3_ENDPOINT"),
                "us-east-1",
                true,
                Transport::DevelopmentAllowsHttp,
            )
            .unwrap(),
        ),
        durable: PlaceDeclaration {
            location: PlaceLocation::S3 {
                bucket: BucketName::new(DURABLE_BUCKET).unwrap(),
                credentials: SecretReference::named("storage_durable").unwrap(),
            },
            max_bytes,
        },
        durable_expiry: None,
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes,
        },
        seals_copy: None,
    };
    block_on(Places::open(
        &declaration,
        &secrets,
        Arc::new(SystemClock::new()),
    ))
    .unwrap()
}

/// The durable place seen under the prefix of one run, whose writes to the pointer can wait at
/// a gate until two have arrived, so that two activations race for the same version of it.
struct RunPlace<S> {
    inner: S,
    prefix: String,
    gate_open: Mutex<bool>,
    arrived: AtomicUsize,
}

impl<S: ObjectStore> RunPlace<S> {
    fn new(inner: S, prefix: String) -> Self {
        Self {
            inner,
            prefix,
            gate_open: Mutex::new(true),
            arrived: AtomicUsize::new(0),
        }
    }

    fn inner_key(&self, key: &ObjectKey) -> ObjectKey {
        ObjectKey::new(&format!("{}/{}", self.prefix, key.as_str())).unwrap()
    }

    fn close_gate(&self) {
        self.arrived.store(0, Ordering::SeqCst);
        *self.gate_open.lock().unwrap() = false;
    }

    async fn pass_gate(&self, key: &ObjectKey) {
        if *self.gate_open.lock().unwrap() || key.as_str() != "models/active" {
            return;
        }
        self.arrived.fetch_add(1, Ordering::SeqCst);
        poll_fn(|context| {
            if self.arrived.load(Ordering::SeqCst) >= 2 {
                Poll::Ready(())
            } else {
                context.waker().wake_by_ref();
                Poll::Pending
            }
        })
        .await;
    }
}

impl<S: ObjectStore> ObjectStore for RunPlace<S> {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.pass_gate(key).await;
        self.inner.create(&self.inner_key(key), bytes).await
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.pass_gate(key).await;
        self.inner
            .update(&self.inner_key(key), bytes, expected)
            .await
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.inner.read(&self.inner_key(key)).await
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        let run = ObjectKey::new(&self.prefix).unwrap();
        let inner = prefix.map_or(run, |prefix| self.inner_key(prefix));
        let listed = self.inner.list(Some(&inner)).await?;
        Ok(listed
            .into_iter()
            .map(|entry| ObjectEntry {
                key: ObjectKey::new(entry.key.as_str().get(self.prefix.len() + 1..).unwrap())
                    .unwrap(),
                size: entry.size,
            })
            .collect())
    }
}

/// Runs `one` and `two` together, polling each until both are done.
async fn join<A: Future, B: Future>(one: A, two: B) -> (A::Output, B::Output) {
    let (mut one, mut two) = (pin!(one), pin!(two));
    let (mut first, mut second) = (None, None);
    poll_fn(|context| {
        if first.is_none()
            && let Poll::Ready(output) = one.as_mut().poll(context)
        {
            first = Some(output);
        }
        if second.is_none()
            && let Poll::Ready(output) = two.as_mut().poll(context)
        {
            second = Some(output);
        }
        if first.is_some() && second.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (first.unwrap(), second.unwrap())
}

/// The model document and a publication with the catalog documents of the conformance model
/// `name` of Menura.
fn conformance(name: &str) -> (Vec<u8>, PublicationState) {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models")
        .join(name);
    let read = |file: &str| {
        fs::read(directory.join(file)).unwrap_or_else(|_| {
            panic!("the Menura conformance models are absent: run `just upstream`")
        })
    };
    let catalog = CatalogDocuments::new(read("catalog-schema.json"), read("catalog-state.json"));
    let publication = AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog,
    );
    (read("model.yaml"), PublicationState::Adopted(publication))
}

/// Activates `versions[0]` on `replicas[0]` and `versions[1]` on `replicas[1]` at once, both
/// past the read of the pointer before either writes it; checks that exactly one wins and the
/// other fails with the conflict, and returns the winner.
fn race<S: ObjectStore>(
    place: &RunPlace<S>,
    replicas: [&DurableModelRegistry<&RunPlace<S>>; 2],
    versions: [&ModelVersion; 2],
    publication: &PublicationState,
    alice: &Administrator,
) -> ModelVersion {
    place.close_gate();
    let (one, two) = block_on(join(
        replicas[0].activate(versions[0], publication, alice),
        replicas[1].activate(versions[1], publication, alice),
    ));
    let outcomes = [
        one.map(|entry| entry.version),
        two.map(|entry| entry.version),
    ];
    let won: Vec<_> = outcomes
        .iter()
        .filter_map(|outcome| outcome.clone().ok())
        .collect();
    assert_eq!(won.len(), 1, "{outcomes:?}");
    assert!(
        outcomes.contains(&Err(ModelRegistryError::ActivationConflict)),
        "{outcomes:?}"
    );
    won[0].clone()
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn adm_3_5_the_registry_activates_atomically_on_object_storage() {
    let run = generate_request_id(&SystemClock::new(), &SystemRandomness::new())
        .unwrap()
        .to_string();
    let root = std::env::temp_dir().join(format!("accipiter-model-registry-{run}"));
    let places = open_replica(&root);
    let place = RunPlace::new(places.durable(), format!("tests/{run}"));
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
    let first = DurableModelRegistry::new(&place, clock.clone(), SecondApprover::NotRequired);
    let second = DurableModelRegistry::new(&place, clock.clone(), SecondApprover::NotRequired);
    let alice = Administrator::new(
        IssuerId::new("company".to_owned()).unwrap(),
        Subject::new("alice".to_owned()).unwrap(),
    );
    let (model, publication) = conformance("cat-state-valid-001");
    let (other_model, _) = conformance("cat-state-period-001");

    let created = block_on(first.register(model.clone(), None, &publication, &alice)).unwrap();
    assert!(matches!(created, Registration::Created(_)), "{created:?}");
    let again = block_on(second.register(model.clone(), None, &publication, &alice)).unwrap();
    assert_eq!(
        again,
        Registration::AlreadyRegistered(created.entry().clone())
    );
    let version = created.entry().version.clone();
    let other = block_on(first.register(other_model, None, &publication, &alice))
        .unwrap()
        .entry()
        .version
        .clone();

    let won = race(
        &place,
        [&first, &second],
        [&version, &other],
        &publication,
        &alice,
    );
    clock.advance(Duration::from_secs(5));
    for registry in [&first, &second] {
        let state = block_on(registry.active()).unwrap();
        let active = state.require().unwrap();
        assert_eq!(active.version(), &won);
        let expected = if won == version {
            &model
        } else {
            &conformance("cat-state-period-001").0
        };
        assert_eq!(active.content(), expected.as_slice());
    }
    let _ = fs::remove_dir_all(root);
}
