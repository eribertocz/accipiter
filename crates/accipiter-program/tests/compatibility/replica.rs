//! A replica the test runs as its own process, `accipiter serve`, from a directory of its own:
//! the configuration, the same for both versions, the secrets directory and the local
//! place. Its standard output and error go to `serve.log` of that directory.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::http::try_send;
use super::lake::DATA_SOURCE;
use super::stores::{CATALOG_BUCKET, DURABLE_BUCKET, REGION, WORK_BUCKET, endpoint};
use crate::common::installation::free_address;
use crate::common::served::send_stop;

/// The receipt signing key of the previous replica: an invented Ed25519 key (RCP-4.2).
pub const PREVIOUS_RECEIPT_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIBERERERERERERERERERERERERERERERERERERERERER\n\
-----END PRIVATE KEY-----\n";

/// The receipt signing key of the current replica: another invented key, so each receipt names
/// the key of the replica that signed it.
pub const CURRENT_RECEIPT_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEICIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIi\n\
-----END PRIVATE KEY-----\n";

/// The ticket-signing key, another key than both receipt keys (SES-2.3): both
/// replicas have it, so each accepts the tickets of the other.
const SESSION_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIDMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMz\n\
-----END PRIVATE KEY-----\n";

/// The seal signing key, another key than the others (AUD-7.2).
const SEAL_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIERERERERERERERERERERERERERERERERERERERERERE\n\
-----END PRIVATE KEY-----\n";

/// The pause between two asks of `/readyz`.
const READY_PAUSE: Duration = Duration::from_millis(250);

/// How many times `/readyz` is asked before the replica counts as not starting: three minutes
/// of pauses (API-9.2).
const READY_ATTEMPTS: u32 = 720;

/// The version of the previous replica: the last release before the version of the branch
/// (ADM-8.3, TST-2.14).
pub const PREVIOUS: &str = "0.7.0";

/// The name of the replica of the branch, whose version may still be the previous one.
pub const CURRENT: &str = "the branch";

/// The keys of `[cache.shared]` that the previous version does not know (CCH-11.1): they are
/// added once every replica runs the version of the branch.
pub const LATER_CACHE_KEYS: &str = "max_entries = 1000\nread_timeout_ms = 5000\n";

/// Where the replicas of one run find their shared stores.
pub struct Shared<'a> {
    /// The prefix of the run's catalog in the catalog bucket.
    pub catalog_prefix: &'a str,
    /// The Mergus environment of the run.
    pub environment: &'a str,
    /// The encryption key of the shared tier: that of the run, so no run finds the results of
    /// another (CCH-3.2).
    pub cache_key: &'a str,
    /// More keys of `[cache.shared]`.
    pub more_cache_keys: &'a str,
}

/// The configuration of a replica that listens on `address` with its local place at
/// `local_temp`: the same text for both versions otherwise (ADM-2.9). 0.7.0 accepts
/// `[cache]` and does not read it, nor the secret it names.
pub fn configuration(shared: &Shared<'_>, address: SocketAddr, local_temp: &Path) -> String {
    let catalog = format!("s3://{CATALOG_BUCKET}/{}/", shared.catalog_prefix);
    let local_temp = local_temp.to_string_lossy().replace('\\', "/");
    format!(
        "business_time_zone = \"America/La_Paz\"\nenvironment = \"development\"\n\n\
         [identity]\nresource = \"https://a.test.example\"\ndev_issuer = true\n\n\
         [doors.api]\nenabled = true\nlisten = \"{address}\"\n\n\
         [limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
         max_result_bytes = \"512MB\"\nrequests_per_minute = 120\nconcurrent_requests = 8\n\
         workers = 1\nworker_memory = \"1GB\"\nworker_threads = 1\nworker_temp = \"1GB\"\n\n\
         [mergus]\ncatalog_url = \"{catalog}\"\ncredentials = \"secret:mergus_catalog_read\"\n\
         environment = \"{environment}\"\n\n\
         [storage.s3]\nendpoint = \"{endpoint}\"\nregion = \"{REGION}\"\npath_style = true\n\n\
         [secrets]\ndirectory = \"secrets\"\n\n\
         [storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
         [storage.durable]\nurl = \"s3://{DURABLE_BUCKET}\"\n\
         credentials = \"secret:storage_durable\"\nmax_bytes = \"1GB\"\n\n\
         [storage.seals]\nurl = \"s3://accipiter-seals\"\ncredentials = \"secret:storage_seals\"\n\
         max_bytes = \"1GB\"\n\n\
         [storage.work]\nurl = \"s3://{WORK_BUCKET}\"\ncredentials = \"secret:storage_work\"\n\
         max_bytes = \"1GB\"\n\n\
         [storage.local_temp]\npath = \"{local_temp}\"\nmax_bytes = \"1GB\"\n\n\
         [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n\
         [audit]\nretention_days = 1825\nsealed_key = \"secret:accipiter_audit_master_key\"\n\
         seal_signing_key = \"secret:accipiter_audit_seal_key\"\n\n\
         [sessions]\nsigning_key = \"secret:accipiter_session_key\"\n\
         publication_poll_seconds = 10\n\n\
         [cache]\nenabled = true\n\n[cache.memory]\nmax_bytes = 134217728\n\n\
         [cache.shared]\nmax_bytes = 134217728\nlookup_timeout_ms = 1000\n{more_cache_keys}\
         encryption_key = \"secret:accipiter_cache_key\"\n\n\
         [executors.duckdb.sources.\"{DATA_SOURCE}\"]\ncredentials = \"secret:conformance_read\"\n\n\
         [discover]\nvalue_search_fields = [\"ORDERS.STATUS\"]\n",
        environment = shared.environment,
        more_cache_keys = shared.more_cache_keys,
        endpoint = endpoint(),
    )
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// The directory `name` under `root`, readable by its owner only.
pub fn private_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// Writes the secrets directory `secrets` of `directory`, owner only (OPS-4.1): `files` and
/// nothing else.
pub fn write_secrets(directory: &Path, files: &[(&str, &str)]) -> PathBuf {
    let secrets = private_directory(directory, "secrets");
    for (name, content) in files {
        let file = secrets.join(name);
        fs::write(&file, content).unwrap();
        restrict(&file, 0o600);
    }
    secrets
}

/// A running replica; it is stopped when dropped.
pub struct Replica {
    /// Which version it is, for the messages of the assertions.
    pub name: &'static str,
    /// Where its API door listens.
    pub address: SocketAddr,
    directory: PathBuf,
    child: Child,
}

impl Replica {
    /// Writes the configuration and the secrets of a replica under `directory`, checks the
    /// configuration with `program` (ADM-2.9), starts `program serve` and waits until
    /// `/readyz` answers 200 (API-9.2).
    pub fn start(
        name: &'static str,
        program: &Path,
        directory: PathBuf,
        shared: &Shared<'_>,
        receipt_key: &str,
    ) -> Self {
        let address = free_address();
        let local_temp = private_directory(&directory, "local_temp");
        let text = configuration(shared, address, &local_temp);
        fs::write(directory.join("accipiter.toml"), text).unwrap();
        let (store, seals) = (
            super::stores::store_credentials(),
            super::stores::seals_credentials(),
        );
        write_secrets(
            &directory,
            &[
                ("mergus_catalog_read", &store),
                ("storage_durable", &store),
                ("storage_work", &store),
                ("storage_seals", &seals),
                ("accipiter_receipt_key", receipt_key),
                ("accipiter_session_key", SESSION_KEY),
                (
                    "accipiter_audit_master_key",
                    "WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo\n",
                ),
                ("accipiter_audit_seal_key", SEAL_KEY),
                (
                    "accipiter_owner_digest_key",
                    "T09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT08\n",
                ),
                ("accipiter_cache_key", shared.cache_key),
                ("conformance_read", "invented-key\ninvented-secret\n"),
            ],
        );
        assert_configuration_valid(name, program, &directory);
        let log = fs::File::create(directory.join("serve.log")).unwrap();
        let child = Command::new(program)
            .args(["serve", "--config", "accipiter.toml"])
            .current_dir(&directory)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let mut replica = Self {
            name,
            address,
            directory,
            child,
        };
        replica.wait_until_ready();
        replica
    }

    /// Waits until `/readyz` answers 200; fails with the log of the replica when it stops or
    /// does not become ready in time.
    fn wait_until_ready(&mut self) {
        for _ in 0..READY_ATTEMPTS {
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!(
                    "the {} replica stopped ({status}): {}",
                    self.name,
                    self.log()
                );
            }
            let ready = try_send(self.address, "GET", "/readyz", None, None)
                .is_some_and(|answer| answer.status == 200);
            if ready {
                return;
            }
            std::thread::sleep(READY_PAUSE);
        }
        panic!("the {} replica is not ready: {}", self.name, self.log());
    }

    /// Stops the replica as an operator does, with SIGTERM, and waits for its end (ADM-10.3).
    pub fn stop(mut self) {
        send_stop(self.child.id());
        for _ in 0..READY_ATTEMPTS {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "{}: {status}", self.name);
                return;
            }
            std::thread::sleep(READY_PAUSE);
        }
        panic!("the {} replica does not stop: {}", self.name, self.log());
    }

    /// What the replica wrote on its standard output and error.
    pub fn log(&self) -> String {
        fs::read_to_string(self.directory.join("serve.log")).unwrap_or_default()
    }
}

impl Drop for Replica {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Asserts that `program check` finds the configuration of `directory` valid (ADM-2.9).
fn assert_configuration_valid(name: &str, program: &Path, directory: &Path) {
    let output = Command::new(program)
        .args(["check", "--config", "accipiter.toml"])
        .current_dir(directory)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "the configuration is valid for the {name} replica: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}
