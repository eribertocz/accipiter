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
use accipiter_storage::secrets::SecretReader;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use super::documents::DATA_SOURCE;
use super::observe::{Answer, Events, ask, open_session};
use super::replica::Replica;
use super::stores::Stores;
use super::upstream::{Inputs, private_directory, write_secrets};
use crate::configuration::{Configuration, load, reference_schema};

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
    stores: Stores,
    /// The Mergus environment of the run, which no other has.
    pub(super) environment: String,
    snapshots: BTreeMap<String, u64>,
    cached: bool,
}

impl Run {
    /// A fresh run named `name`, whose lake holds one snapshot for each of `publications`, in
    /// order, every row of which names its publication; or `None` when an input is absent
    /// outside CI. The snapshots are all committed before any replica starts: the worker
    /// processes attach the `DuckLake` catalog, a `DuckDB` file, and while they hold it no
    /// writer can commit to it.
    pub(super) fn new(name: &str, publications: &[&str]) -> Option<Self> {
        Self::with_stores(name, publications, true)
    }

    /// [`Self::new`] with every place and the catalog in directories of the run: nothing needs
    /// a server.
    pub(super) fn on_disk(name: &str, publications: &[&str]) -> Option<Self> {
        Self::with_stores(name, publications, false)
    }

    fn with_stores(name: &str, publications: &[&str], server: bool) -> Option<Self> {
        let clock = SystemClock::new();
        let id = generate_request_id(&clock, &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-consistency-{name}-{id}"));
        let _ = fs::remove_dir_all(&root);
        let (inputs, worker) = super::upstream::inputs(&root, server)?;
        let snapshots = publications
            .iter()
            .map(|id| ((*id).to_owned(), inputs.commit(id)))
            .collect();
        let stores = if server {
            Stores::in_buckets(&root, &format!("runs/{id}/catalog"))
        } else {
            Stores::on_disk(&root)
        };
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
            stores,
            environment: format!("run-{id}"),
            snapshots,
            cached: false,
        })
    }

    /// The same run, whose replicas have the result cache on, with its shared tier, or off
    /// (CCH-1.7). The tier has a key of the run: no run finds the results of another.
    pub(super) const fn cached(mut self, cached: bool) -> Self {
        self.cached = cached;
        self
    }

    /// Withdraws `id` as Mergus would: its marker first, and then the pointer moves to `to`
    /// (MG-REQ-0256).
    pub(super) fn withdraw(&self, id: &str, to: &str) {
        self.mark_withdrawn(id);
        self.publish(to, Kind::Valid);
    }

    /// Writes the marker of the withdrawal of `id` (MG-REQ-0256).
    pub(super) fn mark_withdrawn(&self, id: &str) {
        let marker = format!("envs/{}/withdrawn/{id}.json", self.environment);
        self.runtime.block_on(self.put(&marker, b"{}".to_vec()));
    }

    /// Publishes `id`, whose data and versions are those of `previous`, the publication that it
    /// names before it, with its manifest changed by `change`.
    pub(super) fn publish_after(&self, id: &str, previous: &str, change: impl FnOnce(&mut Value)) {
        let mut manifest = self.inputs.manifest(id, self.snapshots[previous]);
        manifest["previous_manifest_id"] = json!(previous);
        change(&mut manifest);
        self.runtime.block_on(self.point_to(id, &manifest));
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
        self.point_to(id, &manifest).await;
    }

    /// Writes `manifest`, then moves the pointer to it.
    async fn point_to(&self, id: &str, manifest: &Value) {
        self.put(
            &format!("manifests/{id}.json"),
            serde_json::to_vec(manifest).unwrap(),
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
        self.stores.put(key, bytes).await;
    }

    /// Registers the conformance model under a description of this run and activates it,
    /// validated against the publication `first` (ADM-3.1, ADM-3.4).
    pub(super) fn activate_model(&self, first: &str) {
        let configuration = self.configuration("model");
        let directory = configuration.secrets_directory.clone().unwrap();
        let secrets = SecretReader::open(&directory).unwrap();
        let catalog = super::super::publication::open_catalog(
            configuration.mergus.catalog.as_ref().unwrap(),
            &secrets,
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
        self.start(self.configuration(name))
    }

    /// Starts the replica `name` without the section `[mergus]` (ADM-10.13).
    pub(super) fn replica_without_catalog(&self, name: &str) -> Replica {
        let mut configuration = self.configuration(name);
        configuration.mergus.catalog = None;
        self.start(configuration)
    }

    /// Starts the replica `name` of a run on disk with the place of Mergus, written with `end`, in
    /// `mergus.location` (ADM-10.14).
    pub(super) fn replica_of_the_place_of_mergus(&self, name: &str, end: &str) -> Replica {
        let mut configuration = self.configuration(name);
        let path = self.root.join(name).join("accipiter.toml");
        let root = self.root.to_string_lossy().replace('\\', "/");
        let catalog = format!("catalog_url = \"{root}/catalog\"");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(&catalog), "the catalog of the run is on disk");
        let text = text.replacen(&catalog, &format!("location = \"{root}{end}\""), 1);
        fs::write(&path, text).unwrap();
        configuration.mergus = load(&[path], &reference_schema().schema).unwrap().mergus;
        self.start(configuration)
    }

    fn start(&self, configuration: Configuration) -> Replica {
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
    pub(super) fn configuration(&self, name: &str) -> Configuration {
        let directory = private_directory(&self.root, name);
        let local_temp = private_directory(&directory, "local_temp");
        self.stores.write_secrets(&directory);
        write_secrets(
            &directory,
            &[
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
                ("accipiter_cache_key", &self.cache_key()),
            ],
        );
        let path = directory.join("accipiter.toml");
        fs::write(&path, self.configuration_text(&local_temp)).unwrap();
        let mut configuration = load(&[path], &reference_schema().schema).unwrap();
        configuration.secrets_directory = Some(directory.join("secrets"));
        configuration
    }

    /// The key of the shared tier: 32 bytes in base64url that only this run has.
    fn cache_key(&self) -> String {
        let id: String = self
            .environment
            .chars()
            .filter(char::is_ascii_hexdigit)
            .collect();
        format!("{id:A<43.42}\n")
    }

    fn configuration_text(&self, local_temp: &Path) -> String {
        let stores = self.stores.configuration(&self.environment);
        let cache = if self.cached {
            "[cache]\nenabled = true\n\n[cache.memory]\nmax_bytes = 134217728\n\n\
             [cache.shared]\nmax_bytes = 134217728\nlookup_timeout_ms = 1000\n\
             encryption_key = \"secret:accipiter_cache_key\"\n\n"
        } else {
            ""
        };
        let local_temp = local_temp.to_string_lossy().replace('\\', "/");
        format!(
            "business_time_zone = \"UTC\"\nenvironment = \"development\"\n\n\
             [identity]\nresource = \"https://a.test.example\"\ndev_issuer = true\n\n\
             [doors.api]\nenabled = false\n\n\
             [limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
             max_result_bytes = \"512MB\"\nrequests_per_minute = 100000\n\
             concurrent_requests = 8\nworkers = 1\nworker_memory = \"1GB\"\n\
             worker_threads = 1\nworker_temp = \"1GB\"\n\n\
             {cache}{stores}\n\
             [secrets]\ndirectory = \"secrets\"\n\n\
             [storage.local_temp]\npath = \"{local_temp}\"\nmax_bytes = \"1GB\"\n\n\
             [storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
             [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n\
             [audit]\nretention_days = 1825\nconfirm_timeout_ms = 30000\n\
             sealed_key = \"secret:accipiter_audit_master_key\"\n\
             seal_signing_key = \"secret:accipiter_audit_seal_key\"\n\n\
             [sessions]\nsigning_key = \"secret:accipiter_session_key\"\n\
             publication_poll_seconds = 10\n\n\
             [executors.duckdb.sources.\"{DATA_SOURCE}\"]\n\
             credentials = \"secret:conformance_read\"\n"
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
    replica.purges.read_when_due().await;
    replica.adopter.read_when_due().await;
}
