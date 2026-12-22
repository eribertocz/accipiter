//! Where a run of a consistency case keeps its Mergus catalog and its places: the buckets of the
//! S3-compatible server, or directories of the run, which need no server.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_ports::SystemClock;
use accipiter_storage::s3::{BucketAddress, PutCondition, PutOutcome, S3Bucket};
use accipiter_storage::secrets::{SecretReader, SecretReference};

use super::upstream::{private_directory, variable, write_secrets};

/// The bucket of the Mergus catalog, which the `object-storage` job creates.
const CATALOG_BUCKET: &str = "mergus-catalog";
/// The S3 region of the signatures.
const REGION: &str = "us-east-1";

/// The Mergus catalog and the durable, seals and work places of a run.
pub(super) enum Stores {
    /// In the buckets of the S3-compatible server.
    Buckets {
        /// The writer of the bucket of the Mergus catalog.
        writer: Box<S3Bucket>,
        /// The catalog root of the run in its bucket.
        prefix: String,
    },
    /// In directories under this one (OPS-2.8, ADM-10.13).
    Directories(PathBuf),
}

impl Stores {
    /// In the buckets, with the catalog of the run in `root` at `prefix`.
    pub(super) fn in_buckets(root: &Path, prefix: &str) -> Self {
        Self::Buckets {
            writer: Box::new(catalog_writer(root)),
            prefix: prefix.to_owned(),
        }
    }

    /// In new directories of `root`.
    pub(super) fn on_disk(root: &Path) -> Self {
        for place in ["durable", "seals", "work", "catalog"] {
            private_directory(root, place);
        }
        Self::Directories(root.to_path_buf())
    }

    /// Writes `bytes` at `key` of the Mergus catalog.
    pub(super) async fn put(&self, key: &str, bytes: Vec<u8>) {
        match self {
            Self::Buckets { writer, prefix } => {
                let key = format!("{prefix}/{key}");
                let written = writer.put(&key, bytes, PutCondition::None).await;
                assert!(matches!(written, Ok(PutOutcome::Written(_))), "{key}");
            }
            Self::Directories(root) => {
                let file = root.join("catalog").join(key);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, bytes).unwrap();
            }
        }
    }

    /// Writes the credentials the buckets need to the secrets directory of `directory`.
    pub(super) fn write_secrets(&self, directory: &Path) {
        if matches!(self, Self::Directories(_)) {
            return;
        }
        let store = store_credentials();
        let seals = format!(
            "{}\n{}\n",
            variable("ACCIPITER_TEST_S3_SEALS_ACCESS_KEY_ID"),
            variable("ACCIPITER_TEST_S3_SEALS_SECRET_ACCESS_KEY")
        );
        write_secrets(
            directory,
            &[
                ("mergus_catalog_read", &store),
                ("storage_durable", &store),
                ("storage_work", &store),
                ("storage_seals", &seals),
            ],
        );
    }

    /// The sections of the Mergus catalog and of the durable, seals and work places.
    pub(super) fn configuration(&self, environment: &str) -> String {
        let prefix = match self {
            Self::Buckets { prefix, .. } => prefix,
            Self::Directories(root) => return directories(root, environment),
        };
        format!(
            "[mergus]\ncatalog_url = \"s3://{CATALOG_BUCKET}/{prefix}/\"\n\
             credentials = \"secret:mergus_catalog_read\"\nenvironment = \"{environment}\"\n\n\
             [storage.s3]\nendpoint = \"{endpoint}\"\nregion = \"{REGION}\"\npath_style = true\n\n\
             [storage.durable]\nurl = \"s3://accipiter-durable\"\n\
             credentials = \"secret:storage_durable\"\nmax_bytes = \"1GB\"\n\n\
             [storage.seals]\nurl = \"s3://accipiter-seals\"\n\
             credentials = \"secret:storage_seals\"\nmax_bytes = \"1GB\"\n\n\
             [storage.work]\nurl = \"s3://accipiter-work\"\ncredentials = \"secret:storage_work\"\n\
             max_bytes = \"1GB\"\n",
            endpoint = variable("ACCIPITER_TEST_S3_ENDPOINT"),
        )
    }
}

/// The writer of the bucket of the Mergus catalog, for a run in `root`.
fn catalog_writer(root: &Path) -> S3Bucket {
    let setup = private_directory(root, "setup");
    let secrets = write_secrets(&setup, &[("storage", &store_credentials())]);
    let credentials = SecretReader::open(&secrets)
        .unwrap()
        .s3_credentials(&SecretReference::named("storage").unwrap())
        .unwrap();
    let endpoint = variable("ACCIPITER_TEST_S3_ENDPOINT");
    let address = BucketAddress {
        endpoint: &endpoint,
        region: REGION,
        path_style: true,
        bucket: CATALOG_BUCKET,
        allow_http: true,
    };
    S3Bucket::new(&address, credentials, Arc::new(SystemClock::new())).unwrap()
}

/// The credentials of the durable, work and catalog buckets, as a secrets file holds them.
fn store_credentials() -> String {
    format!(
        "{}\n{}\n",
        variable("ACCIPITER_TEST_S3_ACCESS_KEY_ID"),
        variable("ACCIPITER_TEST_S3_SECRET_ACCESS_KEY")
    )
}

/// [`Stores::configuration`] of the directories of `root`.
fn directories(root: &Path, environment: &str) -> String {
    let root = root.to_string_lossy().replace('\\', "/");
    format!(
        "[mergus]\ncatalog_url = \"{root}/catalog\"\nenvironment = \"{environment}\"\n\n\
         [storage.durable]\nurl = \"{root}/durable\"\n\
         [storage.seals]\nurl = \"{root}/seals\"\n\
         [storage.work]\nurl = \"{root}/work\"\n"
    )
}
