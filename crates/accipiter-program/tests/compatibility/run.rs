//! One run of the coexistence test: its lake and publications, its shared stores and the replicas
//! it starts over them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use accipiter_ports::{SystemClock, SystemRandomness, generate_request_id};

use super::inputs::Inputs;
use super::lake::{Lake, Publication};
use super::replica::{
    CURRENT, CURRENT_RECEIPT_KEY, PREVIOUS, PREVIOUS_RECEIPT_KEY, Replica, Shared, write_secrets,
};
use super::stores::{self, CATALOG_BUCKET, WORK_BUCKET};
use crate::common;

/// How many times, a second apart, the shared tier is listed before a result counts as not
/// written.
const WRITE_ATTEMPTS: u32 = 30;

/// One run of the test: its directory, its identifier and its shared stores.
pub struct Run {
    /// Its directory.
    pub root: PathBuf,
    /// Its identifier.
    pub id: String,
    catalog_prefix: String,
    environment: String,
    cache_key: String,
    /// The lake and its publications.
    pub lake: Lake,
}

impl Run {
    /// A fresh run: the lake with the data of the conformance model, and its first publication
    /// in the catalog bucket.
    pub fn prepare(inputs: &Inputs) -> Self {
        let id = generate_request_id(&SystemClock::new(), &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-compatibility-{id}"));
        let digits: String = id.chars().filter(char::is_ascii_hexdigit).collect();
        let run = Self {
            lake: Lake::create(&root, &inputs.model),
            // 32 bytes in base64url.
            cache_key: format!("{digits:A<43.42}\n"),
            catalog_prefix: format!("runs/{id}/catalog"),
            environment: format!("run-{id}"),
            root,
            id,
        };
        run.publish(inputs, &run.lake.publications[0]);
        run
    }

    /// The prefix of its catalog and its Mergus environment.
    fn names(&self) -> [&str; 2] {
        [&self.catalog_prefix, &self.environment]
    }

    /// Publishes `publication` as Mergus would.
    pub fn publish(&self, inputs: &Inputs, publication: &Publication) {
        let catalog = stores::bucket(&self.client_secrets(), CATALOG_BUCKET);
        stores::publish(&catalog, self.names(), inputs, &self.lake, publication);
    }

    /// Withdraws `publication` as Mergus would: its marker first, then the pointer moves to
    /// `next` (MG-REQ-0256).
    pub fn withdraw(&self, inputs: &Inputs, publication: &Publication, next: &Publication) {
        let catalog = stores::bucket(&self.client_secrets(), CATALOG_BUCKET);
        stores::mark_withdrawn(&catalog, self.names(), publication);
        self.publish(inputs, next);
    }

    /// Waits until the shared tier holds `count` results of the run: they are written after the
    /// answer (CCH-3.4).
    pub fn wait_for_shared(&self, count: usize) {
        let held = || self.shared_results();
        for _ in 0..WRITE_ATTEMPTS {
            if held() == count {
                return;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        panic!("the shared tier holds {}, not {count}", held());
    }

    /// How many results of the run the shared tier holds.
    pub fn shared_results(&self) -> usize {
        let work = stores::bucket(&self.client_secrets(), WORK_BUCKET);
        stores::shared_results(&work, &self.cache_key)
    }

    /// The secrets directory of the test's own clients of the buckets.
    pub fn client_secrets(&self) -> PathBuf {
        let directory = self.root.join("client");
        std::fs::create_dir_all(&directory).unwrap();
        write_secrets(
            &directory,
            &[
                ("storage", &stores::store_credentials()),
                ("storage_seals", &stores::seals_credentials()),
            ],
        )
    }

    fn shared(&self) -> Shared<'_> {
        Shared {
            catalog_prefix: &self.catalog_prefix,
            environment: &self.environment,
            cache_key: &self.cache_key,
            more: "",
        }
    }

    /// The replica of the previous version, from the binaries of its release.
    pub fn start_previous(&self, inputs: &Inputs) -> Replica {
        let directory = self.root.join("previous");
        std::fs::create_dir_all(&directory).unwrap();
        let program = inputs.previous_program();
        Replica::start(
            PREVIOUS,
            &program,
            directory,
            &self.shared(),
            PREVIOUS_RECEIPT_KEY,
        )
    }

    /// The current replica, from the binaries of the branch, installed side by side (OPS-1.1).
    pub fn start_current(&self, inputs: &Inputs) -> Replica {
        self.start_current_with(inputs, "")
    }

    /// As [`Self::start_current`], with `more` after its configuration.
    pub fn start_current_with(&self, inputs: &Inputs, more: &str) -> Replica {
        let directory = self.root.join("current");
        let bin = directory.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let program = bin.join(format!("accipiter{suffix}"));
        common::copy_executable(Path::new(env!("CARGO_BIN_EXE_accipiter")), &program);
        common::copy_executable(
            &inputs.worker,
            &bin.join(format!("accipiter-worker{suffix}")),
        );
        Replica::start(
            CURRENT,
            &program,
            directory,
            &Shared {
                more,
                ..self.shared()
            },
            CURRENT_RECEIPT_KEY,
        )
    }

    /// The previous version in the place of the current replica, whose directory it takes: what an
    /// operator does to go back (ADM-8.3).
    pub fn go_back(&self, inputs: &Inputs) -> Replica {
        Replica::start(
            PREVIOUS,
            &inputs.previous_program(),
            self.root.join("current"),
            &self.shared(),
            CURRENT_RECEIPT_KEY,
        )
    }

    /// The model of the conformance case under a description of this run and of `which`, so
    /// that each run and each version registers a model version of its own (ADM-3.2).
    pub fn model(&self, inputs: &Inputs, which: &str) -> String {
        let model = std::fs::read_to_string(inputs.model.join("model.yaml")).unwrap();
        let description =
            "    description: Catalog state with a period without rows that is not listed\n";
        assert!(model.contains(description), "the model has its description");
        model.replacen(
            description,
            &format!(
                "    description: The {which} model of the run {}\n",
                self.id
            ),
            1,
        )
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
