//! One run of the upgrade test: its lake and its publication, its stores and the replicas it starts
//! over them, one after the other.

use std::path::{Path, PathBuf};

use accipiter_ports::{SystemClock, SystemRandomness, generate_request_id};

use super::inputs::Inputs;
use super::lake::Lake;
use super::replica::{
    CURRENT, CURRENT_RECEIPT_KEY, PREVIOUS, PREVIOUS_RECEIPT_KEY, Replica, Shared, write_secrets,
};
use super::stores::{self, CATALOG_BUCKET};
use crate::common;

/// One run of the test: its directory, its identifier and its stores.
pub struct Run {
    root: PathBuf,
    id: String,
    catalog_prefix: String,
    environment: String,
}

impl Run {
    /// A fresh run: the lake with the data of the conformance model, and its publication in the
    /// catalog bucket.
    pub fn prepare(inputs: &Inputs) -> Self {
        let id = generate_request_id(&SystemClock::new(), &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-compatibility-{id}"));
        let run = Self {
            catalog_prefix: format!("runs/{id}/catalog"),
            environment: format!("run-{id}"),
            root,
            id,
        };
        let lake = Lake::create(&run.root, &inputs.model);
        let catalog = stores::bucket(&run.client_secrets(), CATALOG_BUCKET);
        let names = [run.catalog_prefix.as_str(), &run.environment];
        stores::publish(&catalog, names, inputs, &lake);
        run
    }

    /// The secrets directory of the test's own clients of the buckets.
    pub fn client_secrets(&self) -> PathBuf {
        let directory = self.root.join("client");
        std::fs::create_dir_all(&directory).unwrap();
        write_secrets(&directory, &[("storage", &stores::store_credentials())])
    }

    fn shared(&self) -> Shared<'_> {
        Shared {
            catalog_prefix: &self.catalog_prefix,
            environment: &self.environment,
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

    /// The replica of the branch, from its binaries, installed side by side (OPS-1.1).
    pub fn start_current(&self, inputs: &Inputs) -> Replica {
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
            &self.shared(),
            CURRENT_RECEIPT_KEY,
        )
    }

    /// The model of the conformance case under a description of this run, so that each run
    /// registers a model version of its own (ADM-3.2).
    pub fn model(&self, inputs: &Inputs) -> String {
        let model = std::fs::read_to_string(inputs.model.join("model.yaml")).unwrap();
        let description =
            "    description: Catalog state with a period without rows that is not listed\n";
        assert!(model.contains(description), "the model has its description");
        model.replacen(
            description,
            &format!("    description: The model of the run {}\n", self.id),
            1,
        )
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
