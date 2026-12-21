//! One run of a consistency case: its own prefix in the Mergus catalog bucket and its own
//! Mergus environment, so runs share no pointer and no entry of the list of adoptions; its own
//! `DuckLake` catalog, whose data the test creates from the Menura conformance model; and the
//! publications it makes as Mergus would, each with manifests derived from the examples Mergus
//! publishes (TST-3.5, TST-3.6, TST-2.8a).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_contracts::SessionTicket;
use accipiter_ports::{
    Administrator, Clock, IssuerId, ManifestId, ModelRegistry, Subject, SystemClock,
    SystemRandomness, generate_request_id,
};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::{Publications, read_manifest};
use accipiter_storage::places::Places;
use accipiter_storage::s3::{BucketAddress, PutCondition, PutOutcome, S3Bucket};
use accipiter_storage::secrets::{SecretName, SecretsDirectory};
use serde_json::json;
use tokio::runtime::Runtime;

use super::documents::DATA_SOURCE;
use super::observe::{Answer, Events, ask, open_session};
use super::replica::Replica;
use super::upstream::{Inputs, private_directory, variable, write_secrets};
use crate::configuration::{Configuration, load, reference_schema};

/// The bucket of the Mergus catalog, which the `object-storage` job creates.
const CATALOG_BUCKET: &str = "mergus-catalog";
/// The S3 region of the signatures.
const REGION: &str = "us-east-1";
/// The ticket-signing key of every replica: an invented Ed25519 key (SES-2.3).
const SESSION_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIERERERERERERERERERERERERERERERERERERERERERE\n\
-----END PRIVATE KEY-----\n";
/// The receipt signing key of every replica: another invented key (RCP-4.2).
const RECEIPT_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIFVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVV\n\
-----END PRIVATE KEY-----\n";

/// What a publication of a case is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A valid manifest over the model's catalog documents.
    Valid,
    /// A manifest that fails its contract: the Mergus example `invalid/missing_hash.json`.
    ContractInvalid,
    /// A valid manifest whose catalog documents are those of the Menura conformance model
    /// `cat-state-other-schema-001`, against which the active model is not valid.
    ModelIncompatible,
}

/// One run of a case.
pub(super) struct Run {
    /// The runtime every replica of the run runs on.
    pub(super) runtime: Runtime,
    /// The technical events of the replicas while the test watches them.
    pub(super) events: Events,
    root: PathBuf,
    inputs: Inputs,
    worker: PathBuf,
    writer: S3Bucket,
    prefix: String,
    environment: String,
    snapshots: BTreeMap<String, u64>,
}

impl Run {
    /// A fresh run named `name`, whose lake holds one snapshot for each of `publications`, in
    /// order, every row of which names its publication; or `None` when an input is absent
    /// outside CI. The snapshots are all committed before any replica starts: the worker
    /// processes attach the `DuckLake` catalog, a `DuckDB` file, and while they hold it no
    /// writer can commit to it.
    pub(super) fn new(name: &str, publications: &[&str]) -> Option<Self> {
        let clock = SystemClock::new();
        let id = generate_request_id(&clock, &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-consistency-{name}-{id}"));
        let _ = fs::remove_dir_all(&root);
        let (inputs, worker) = super::upstream::inputs(&root)?;
        let snapshots = publications
            .iter()
            .map(|id| ((*id).to_owned(), inputs.commit(id)))
            .collect();
        let setup = private_directory(&root, "setup");
        let secrets = write_secrets(&setup, &[("storage", &store_credentials())]);
        let credentials = SecretsDirectory::open(&secrets)
            .unwrap()
            .s3_credentials(&SecretName::new("storage").unwrap())
            .unwrap();
        let endpoint = variable("ACCIPITER_TEST_S3_ENDPOINT");
        let address = BucketAddress {
            endpoint: &endpoint,
            region: REGION,
            path_style: true,
            bucket: CATALOG_BUCKET,
            allow_http: true,
        };
        let writer = S3Bucket::new(&address, credentials, Arc::new(clock)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        Some(Self {
            runtime,
            events: Events::default(),
            root,
            inputs,
            worker,
            writer,
            prefix: format!("runs/{id}/catalog"),
            environment: format!("run-{id}"),
            snapshots,
        })
    }

    /// Publishes `id` as Mergus would, over its snapshot of the lake, then moves the pointer
    /// to it.
    pub(super) fn publish(&self, id: &str, kind: Kind) {
        self.runtime.block_on(self.published(id, kind));
    }

    /// [`Self::publish`], on the runtime that runs it.
    pub(super) async fn published(&self, id: &str, kind: Kind) {
        let snapshot = self.snapshots[id];
        let manifest = match kind {
            Kind::ContractInvalid => self.inputs.invalid_manifest(id),
            Kind::Valid => self.inputs.manifest(id, snapshot),
            Kind::ModelIncompatible => {
                let mut manifest = self.inputs.manifest(id, snapshot);
                manifest["schema_document_id"]["snapshot"] = json!(format!("other-{snapshot}"));
                let (schema, state) = self.inputs.other_documents();
                self.put(
                    &format!("ducklake%3Aprod/schema/other-{snapshot}.json"),
                    schema,
                )
                .await;
                self.put(
                    &format!("ducklake%3Aprod/state/state-{snapshot}.json"),
                    state,
                )
                .await;
                manifest
            }
        };
        if kind == Kind::Valid {
            let (schema, state) = self.inputs.documents(snapshot);
            self.put("ducklake%3Aprod/schema/42.json", schema).await;
            self.put(
                &format!("ducklake%3Aprod/state/state-{snapshot}.json"),
                state,
            )
            .await;
        }
        self.put(
            &format!("manifests/{id}.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .await;
        let pointer = json!({"manifest_id": id, "moved_at": "2026-12-13T12:00:00.000Z"});
        self.put(
            &format!("envs/{}/latest", self.environment),
            serde_json::to_vec(&pointer).unwrap(),
        )
        .await;
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) {
        let key = format!("{}/{key}", self.prefix);
        let written = self.writer.put(&key, bytes, PutCondition::None).await;
        assert!(matches!(written, Ok(PutOutcome::Written(_))), "{key}");
    }

    /// Registers the conformance model under a description of this run and activates it,
    /// validated against the publication `first` (ADM-3.1, ADM-3.4).
    pub(super) fn activate_model(&self, first: &str) {
        let configuration = self.configuration("model");
        let directory = configuration.secrets_directory.clone().unwrap();
        let secrets = SecretsDirectory::open(&directory).unwrap();
        let catalog = super::super::publication::open_catalog(
            &configuration.mergus,
            Some(&directory),
            Arc::new(SystemClock::new()),
        )
        .unwrap();
        let model = self.inputs.model_text(&self.environment);
        assert!(model.contains(&self.environment), "the model is the run's");
        self.runtime.block_on(async {
            let places = Places::open(
                &configuration.startup.storage,
                &secrets,
                Arc::new(SystemClock::new()),
            )
            .await
            .unwrap();
            let first = ManifestId::new(first).unwrap();
            let publications = Publications::new();
            let publication = read_manifest(&catalog, &first).await.unwrap();
            publications.adopt(publication, Clock::now_utc(&SystemClock::new()));
            let state = publications.state();
            let registry = DurableModelRegistry::new(
                places.durable(),
                Arc::new(SystemClock::new()),
                SecondApprover::NotRequired,
            );
            let administrator = Administrator::new(
                IssuerId::new("company".to_owned()).unwrap(),
                Subject::new("admin-1".to_owned()).unwrap(),
            );
            let registered = registry
                .register(model.into_bytes(), None, &state, &administrator)
                .await
                .unwrap();
            let version = registered.entry().version.clone();
            registry
                .activate(&version, &state, &administrator)
                .await
                .unwrap();
        });
    }

    /// Starts the replica `name`, with a directory of its own and the shared stores.
    pub(super) fn replica(&self, name: &str) -> Replica {
        let configuration = self.configuration(name);
        let worker = self.worker.clone();
        self.events
            .watch(|| self.runtime.block_on(Replica::start(configuration, worker)))
    }

    /// Advances the clock of `replica` by the interval of the reads and lets its adopter read
    /// the pointer, as it is due (SES-6.1).
    pub(super) fn read_pointer(&self, replica: &Replica) {
        self.events
            .watch(|| self.runtime.block_on(read_pointer(replica)));
    }

    /// Opens a session on `replica`.
    pub(super) fn open_session(&self, replica: &Replica) -> SessionTicket {
        self.runtime.block_on(open_session(&replica.path))
    }

    /// Asks the question of the cases on `replica`.
    pub(super) fn ask(&self, replica: &Replica, ticket: Option<&SessionTicket>) -> Answer {
        self.events
            .watch(|| self.runtime.block_on(ask(&replica.path, ticket)))
    }

    /// The `asked.action` of the `system` records `replica` wrote after its start-up record.
    pub(super) fn system_actions(&self, replica: &Replica) -> Vec<String> {
        self.runtime.block_on(replica.system_actions())
    }

    /// The configuration of the replica `name`: the shared buckets, the catalog of the run, a
    /// secrets directory and a local place of its own (ADM-2.9).
    fn configuration(&self, name: &str) -> Configuration {
        let directory = private_directory(&self.root, name);
        let local_temp = private_directory(&directory, "local_temp");
        let store = store_credentials();
        let seals = format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY")
        );
        write_secrets(
            &directory,
            &[
                ("mergus_catalog_read", &store),
                ("storage_durable", &store),
                ("storage_work", &store),
                ("storage_seals", &seals),
                ("accipiter_receipt_key", RECEIPT_KEY),
                ("accipiter_session_key", SESSION_KEY),
                (
                    "accipiter_audit_master_key",
                    "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo\n",
                ),
                (
                    "accipiter_owner_digest_key",
                    "T09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT08\n",
                ),
                ("conformance_read", "invented-key\ninvented-secret\n"),
            ],
        );
        let path = directory.join("accipiter.toml");
        fs::write(&path, self.configuration_text(&local_temp)).unwrap();
        let mut configuration = load(&[path], &reference_schema().schema).unwrap();
        configuration.secrets_directory = Some(directory.join("secrets"));
        configuration
    }

    fn configuration_text(&self, local_temp: &Path) -> String {
        let catalog = format!("s3://{CATALOG_BUCKET}/{}/", self.prefix);
        let local_temp = local_temp.to_string_lossy().replace('\\', "/");
        format!(
            "business_time_zone = \"UTC\"\nenvironment = \"development\"\n\n\
             [identity]\nresource = \"https://a.test.example\"\ndev_issuer = true\n\n\
             [doors.api]\nenabled = false\n\n\
             [limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
             max_result_bytes = \"512MB\"\nrequests_per_minute = 100000\n\
             concurrent_requests = 8\nworkers = 1\nworker_memory = \"1GB\"\n\
             worker_threads = 1\nworker_temp = \"1GB\"\n\n\
             [mergus]\ncatalog_url = \"{catalog}\"\ncredentials = \"secret:mergus_catalog_read\"\n\
             environment = \"{environment}\"\n\n\
             [storage.s3]\nendpoint = \"{endpoint}\"\nregion = \"{REGION}\"\npath_style = true\n\n\
             [secrets]\ndirectory = \"secrets\"\n\n\
             [storage.durable]\nurl = \"s3://accipiter-durable\"\n\
             credentials = \"secret:storage_durable\"\nmax_bytes = \"1GB\"\n\n\
             [storage.seals]\nurl = \"s3://accipiter-seals\"\n\
             credentials = \"secret:storage_seals\"\nmax_bytes = \"1GB\"\n\n\
             [storage.work]\nurl = \"s3://accipiter-work\"\ncredentials = \"secret:storage_work\"\n\
             max_bytes = \"1GB\"\n\n\
             [storage.local_temp]\npath = \"{local_temp}\"\nmax_bytes = \"1GB\"\n\n\
             [storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
             [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n\
             [audit]\nretention_days = 1825\nsealed_key = \"secret:accipiter_audit_master_key\"\n\
             seal_signing_key = \"secret:accipiter_audit_seal_key\"\n\n\
             [sessions]\nsigning_key = \"secret:accipiter_session_key\"\n\
             publication_poll_seconds = 10\n\n\
             [executors.duckdb.sources.\"{DATA_SOURCE}\"]\n\
             credentials = \"secret:conformance_read\"\n",
            environment = self.environment,
            endpoint = variable("ACCIPITER_TEST_S3_ENDPOINT"),
        )
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Advances the clock of `replica` by the interval of the reads and lets its adopter read the
/// pointer, as it is due (SES-6.1). The configuration sets that interval to 10 seconds, so that
/// the two reads of a case stay within the 60 seconds after which the list of closed sessions,
/// read at start-up, counts as stale (SES-7.3).
pub(super) async fn read_pointer(replica: &Replica) {
    replica.clock.advance(replica.interval);
    replica.adopter.read_when_due().await;
}

/// The credentials of the durable, work and catalog buckets, as a secrets file holds them.
fn store_credentials() -> String {
    format!(
        "{}\n{}\n",
        variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
        variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
    )
}
