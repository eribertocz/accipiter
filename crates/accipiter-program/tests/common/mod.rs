//! Helpers shared by the integration tests: run the built binary and manage scratch directories.

#![allow(
    dead_code,
    reason = "each test binary uses only a part of the shared helpers"
)]

pub mod installation;
pub mod issuer;
pub mod served;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The general limits every configuration declares (LIM-1.1, ADM-2.9), as the reference shows them.
pub const GENERAL_LIMITS: &str = "\n[limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
                                  max_result_bytes = \"512MB\"\nrequests_per_minute = 120\n\
                                  concurrent_requests = 8\nworkers = 4\nworker_memory = \"4GB\"\n\
                                  worker_threads = 4\nworker_temp = \"8GB\"\n";

/// The keys of the Mergus catalog every configuration declares (ADM-2.9, SES-6.2). The
/// endpoint refuses connections, so `serve` starts without a publication.
pub const MERGUS_CATALOG: &str = "\n[mergus]\ncatalog_url = \"s3://mergus-catalog\"\n\
                                  credentials = \"secret:mergus_catalog_read\"\n\
                                  environment = \"prod\"\n\n[storage.s3]\n\
                                  endpoint = \"https://127.0.0.1:9\"\nregion = \"us-east-1\"\n";

/// The root key of the start-up (ADM-2.9, REC-2.6): it goes before every table.
pub const BUSINESS_TIME_ZONE: &str = "business_time_zone = \"America/La_Paz\"\n";

/// The tables of the start-up (ADM-2.9, OPS-2.1, RCP-4.2, SES-2.9), as the reference shows them.
pub const STARTUP_TABLES: &str = "\n[storage.durable]\nurl = \"s3://accipiter-durable\"\n\
     credentials = \"secret:storage_durable\"\nmax_bytes = \"200GB\"\n\n[storage.seals]\n\
     url = \"s3://accipiter-seals\"\ncredentials = \"secret:storage_seals\"\nmax_bytes = \"20GB\"\n\n\
     [storage.work]\nurl = \"s3://accipiter-work\"\ncredentials = \"secret:storage_work\"\n\
     max_bytes = \"600GB\"\n\n[storage.local_temp]\npath = \"/var/lib/accipiter/tmp\"\n\
     max_bytes = \"100GB\"\n\n[storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
     [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n\
     [audit]\nretention_days = 1825\nsealed_key = \"secret:accipiter_audit_master_key\"\n\
     seal_signing_key = \"secret:accipiter_audit_seal_key\"\n\n\
     [sessions]\nsigning_key = \"secret:accipiter_session_key\"\n";

/// `secrets.directory`, which is required (ADM-2.9): `secrets` in the directory of the run,
/// which [`Scratch::write_secrets`] fills.
pub const SECRETS_DIRECTORY: &str = "\n[secrets]\ndirectory = \"secrets\"\n";

/// What one run of the binary produced.
pub struct Run {
    /// Everything written to standard output.
    pub stdout: String,
    /// Everything written to standard error.
    pub stderr: String,
    /// The exit status.
    pub status: i32,
}

/// The directory of the invented configuration files.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

/// Run `accipiter` with `arguments`, in `directory`, with an empty environment.
pub fn run_in(directory: &Path, arguments: &[&str]) -> Run {
    run_with(directory, arguments, &[])
}

/// Run `accipiter` with `arguments` in the fixtures directory, with an empty environment.
pub fn run(arguments: &[&str]) -> Run {
    run_in(&fixtures(), arguments)
}

/// Run `accipiter` with `arguments`, in `directory`, with only the variables of `environment`.
pub fn run_with(directory: &Path, arguments: &[&str], environment: &[(&str, &str)]) -> Run {
    run_program(
        Path::new(env!("CARGO_BIN_EXE_accipiter")),
        directory,
        arguments,
        environment,
    )
}

/// The `accipiter` binary in the directory `bin` of `directory`, with an
/// `accipiter-worker` file beside it when `with_worker`, as a release archive installs them
/// (OPS-1.1).
pub fn installed(directory: &Path, with_worker: bool) -> PathBuf {
    let bin = directory.join("bin");
    std::fs::create_dir_all(&bin).expect("the bin directory is created");
    let suffix = std::env::consts::EXE_SUFFIX;
    let program = bin.join(format!("accipiter{suffix}"));
    install_executable(Path::new(env!("CARGO_BIN_EXE_accipiter")), &program);
    if with_worker {
        let worker = bin.join(format!("accipiter-worker{suffix}"));
        std::fs::write(&worker, b"").expect("the worker file is written");
    }
    program
}

/// Installs the executable `source` as `destination`: a second name of the same file, since the
/// binaries of a debug build are large, or a copy when the two are on different file systems.
pub fn install_executable(source: &Path, destination: &Path) {
    if std::fs::hard_link(source, destination).is_err() {
        copy_executable(source, destination);
    }
}

/// Copy the executable `source` to `destination`, so that `destination` can run at once.
///
/// On Unix a child process, `cp`, makes the copy. `std::fs::copy` would hold a write descriptor
/// to `destination` in this process, and a process another test thread forks before that
/// descriptor is closed inherits it until its own `exec`. While any process holds a write
/// descriptor to a file, running the file fails with "Text file busy" (ETXTBSY). Renaming the
/// copy into place does not help: the inherited descriptor refers to the same file. The
/// descriptors of `cp` live in `cp` alone, no thread of this process can pass them on, and the
/// system closes them when `cp` exits, before `status` returns.
///
/// On Windows a file handle opened by the standard library is not inheritable, and no file is
/// busy in that sense, so `std::fs::copy` is enough.
#[cfg(unix)]
pub fn copy_executable(source: &Path, destination: &Path) {
    let status = Command::new("cp")
        .arg("--")
        .arg(source)
        .arg(destination)
        .stdin(Stdio::null())
        .status()
        .expect("cp runs");
    assert!(status.success(), "cp copies the executable: {status}");
}

/// Copy the executable `source` to `destination`, so that `destination` can run at once.
///
/// On Windows a file handle opened by the standard library is not inheritable, so no other
/// process can hold the copy open, and `std::fs::copy` is enough. On Unix a child process makes
/// the copy instead: see the Unix version of this function.
#[cfg(not(unix))]
pub fn copy_executable(source: &Path, destination: &Path) {
    std::fs::copy(source, destination).expect("the executable is copied");
}

/// The variable by which `cargo-llvm-cov` tells an instrumented binary where to write its
/// profile, an absolute path (CIN-1.11). It is the one variable a run keeps beside those of its
/// environment, so that a measured run writes nothing in its working directory.
pub const PROFILE_FILE: &str = "LLVM_PROFILE_FILE";

/// Run `program` with `arguments`, in `directory`, with only the variables of `environment`
/// and, when the coverage check measures the run, [`PROFILE_FILE`].
pub fn run_program(
    program: &Path,
    directory: &Path,
    arguments: &[&str],
    environment: &[(&str, &str)],
) -> Run {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .current_dir(directory)
        .env_clear()
        .envs(environment.iter().copied());
    if let Some(profile) = std::env::var_os(PROFILE_FILE) {
        command.env(PROFILE_FILE, profile);
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs");
    Run {
        stdout: String::from_utf8(output.stdout).expect("standard output is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("standard error is UTF-8"),
        status: output
            .status
            .code()
            .expect("the binary exits with a status"),
    }
}

/// The objects of `stream`, a stream of `serve`, each with the three members every line has
/// (ADM-10.4).
pub fn lines(stream: &str) -> Vec<serde_json::Value> {
    let lines: Vec<serde_json::Value> = stream
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not JSON: {line}")))
        .collect();
    for line in &lines {
        let timestamp = line["timestamp"].as_str().expect("it has its time");
        assert!(timestamp.ends_with('Z'), "{line}");
        assert!(accipiter_core::parse_instant(timestamp).is_some(), "{line}");
        let level = line["level"].as_str().expect("it has its level");
        assert!(["error", "warn", "info", "debug", "trace"].contains(&level));
        assert!(line["message"].is_string(), "{line}");
    }
    lines
}

/// The messages of the lines of `stream`, a stream of `serve`, one per line (ADM-10.4).
pub fn messages_of(stream: &str) -> String {
    let mut messages = String::new();
    for line in lines(stream) {
        messages.push_str(line["message"].as_str().unwrap_or_default());
        messages.push('\n');
    }
    messages
}

/// The report `report` of `accipiter check` without the line of each problem (ADM-2.11a), for the
/// tests of which problems a configuration has, wherever its text puts them.
pub fn without_lines(report: &str) -> String {
    let without = |line: &str| {
        let written = line.split_once(".toml:").and_then(|(file, rest)| {
            let (number, problem) = rest.split_once(": ")?;
            number.parse::<usize>().ok()?;
            Some(format!("{file}.toml: {problem}\n"))
        });
        written.unwrap_or_else(|| format!("{line}\n"))
    };
    report.lines().map(without).collect()
}

/// A fresh, empty directory that is removed when dropped.
pub struct Scratch {
    path: PathBuf,
}

impl Scratch {
    /// Create an empty directory named after the test.
    pub fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("accipiter-program-{}-{name}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("the old scratch directory is removed");
        }
        std::fs::create_dir_all(&path).expect("the scratch directory is created");
        Self { path }
    }

    /// The path of the directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write `content` to the file `name` of the directory and return its path.
    pub fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, content).expect("the file is written");
        path
    }

    /// Create the secrets directory `secrets`, readable by its owner only, with the credentials
    /// of the Mergus catalog of [`MERGUS_CATALOG`] and of the places of [`STARTUP_TABLES`]
    /// (OPS-4.1, OPS-4.1a).
    pub fn write_secrets(&self) {
        let directory = self.path.join("secrets");
        std::fs::create_dir_all(&directory).expect("the secrets directory is created");
        let files = [
            (
                "mergus_catalog_read",
                "invented-access-key\ninvented-secret-key\n",
            ),
            (
                "storage_durable",
                "invented-durable-key\ninvented-durable-secret\n",
            ),
            (
                "storage_seals",
                "invented-seals-key\ninvented-seals-secret\n",
            ),
            ("storage_work", "invented-work-key\ninvented-work-secret\n"),
        ];
        for (name, content) in files {
            let file = directory.join(name);
            std::fs::write(&file, content).expect("the credentials are written");
            restrict(&file, 0o600);
        }
        restrict(&directory, 0o700);
    }

    /// The names of the entries of the directory, sorted.
    pub fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.path)
            .expect("the scratch directory is listed")
            .map(|entry| {
                entry
                    .expect("the entry is read")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

/// Every file under `directory`, at any depth, with its content, but the lock that a running
/// replica keeps on each local place, `_accipiter/lock` (OPS-2.9), which Windows refuses to read
/// and which is no object. Any other file that cannot be read fails the test.
pub fn stored_files(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).expect("the directory is listed") {
            let path = entry.expect("the entry is read").path();
            if path.is_dir() {
                pending.push(path);
            } else if !path.ends_with("_accipiter/lock") {
                let content = std::fs::read(&path)
                    .unwrap_or_else(|error| panic!("{} is read: {error}", path.display()));
                found.push((path, content));
            }
        }
    }
    found
}

#[cfg(unix)]
pub fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .expect("the permissions are set");
}

#[cfg(not(unix))]
pub fn restrict(_path: &Path, _mode: u32) {}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The text of the configuration blocks of `spec/reference/configuration.md`, in order.
pub fn reference_blocks() -> Vec<String> {
    let reference = include_str!("../../../../spec/reference/configuration.md");
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in reference.lines() {
        match (&mut current, line.trim_end()) {
            (None, "```toml") => current = Some(String::new()),
            (Some(_), "```") => blocks.extend(current.take()),
            (Some(block), text) => {
                block.push_str(text);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

/// No count of the use: these tests search nothing.
pub struct NoUsage;

impl accipiter_ports::UsageCounter for NoUsage {
    fn count(&self, _metrics: &[String], _dimensions: &[String]) {}
}

/// No session function: the data request path of these tests opens no session.
pub struct NoSessions;

impl accipiter_ports::Sessions for NoSessions {
    fn answer<'a>(
        &'a self,
        _owner: &'a accipiter_ports::Identity,
        _operation: &'a accipiter_ports::SessionOperation,
        _ticket: Option<&'a accipiter_contracts::SessionTicket>,
    ) -> accipiter_ports::PortFuture<
        'a,
        Result<accipiter_ports::SessionAnswer, accipiter_ports::SessionRefusal>,
    > {
        Box::pin(async {
            Err(accipiter_ports::SessionRefusal::of(
                accipiter_contracts::codes::ErrorCode::SesUnavailable,
            ))
        })
    }

    fn pin<'a>(
        &'a self,
        _owner: &'a accipiter_ports::Identity,
        _ticket: &'a accipiter_contracts::SessionTicket,
        _requested: accipiter_ports::RequestedPin<'a>,
    ) -> accipiter_ports::PortFuture<
        'a,
        Result<accipiter_ports::SessionPin, accipiter_ports::PinRefusal>,
    > {
        Box::pin(async {
            Err(accipiter_ports::SessionRefusal::of(
                accipiter_contracts::codes::ErrorCode::SesUnavailable,
            )
            .into())
        })
    }
}

/// The live `duckdb` table `shop.<name>` of the file `file`, healthy, as a manifest states it.
pub fn live_table(name: &str, file: &std::path::Path) -> accipiter_ports::PublishedTable {
    accipiter_ports::PublishedTable::live(
        format!("shop.{name}"),
        "duckdb".to_owned(),
        file.to_string_lossy().into_owned(),
    )
}

/// No alarm of the audit log is kept: these tests read no audit log.
pub struct NoAuditAlarms;

impl accipiter_audit::AuditMonitor for NoAuditAlarms {
    fn integrity_broken(&self) {}
    fn expiry_failed(&self) {}
    fn expiry_recovered(&self) {}
}

/// The reader of the audit log over `places` (AUD-8).
pub fn audit_reader(
    places: &'static accipiter_storage::places::Places,
) -> std::sync::Arc<dyn accipiter_core::interfaces::AuditReader> {
    std::sync::Arc::new(accipiter_audit::AuditReading::new(
        places.durable(),
        places.seals(),
        std::sync::Arc::new(NoAuditAlarms),
    ))
}

/// The owner digest key of the tests that wire the components by hand (OPS-2.14a).
pub fn owner() -> accipiter_storage::OwnerDigestKey {
    accipiter_storage::OwnerDigestKey::new(&[0x4f; 32])
}

/// The receipts kept in `durable`, read with [`owner`] (API-4.2, OPS-2.14).
pub fn kept_receipts(
    durable: &'static accipiter_storage::places::Place,
) -> std::sync::Arc<dyn accipiter_ports::KeptReceipts> {
    std::sync::Arc::new(accipiter_storage::receipts::DurableReceipts::new(
        durable,
        owner(),
    ))
}

/// The statuses of the requests kept in the work place, read with [`owner`] (API-6.1, OPS-2.14).
pub fn statuses(
    work: &'static accipiter_storage::places::WorkPlace,
) -> std::sync::Arc<dyn accipiter_ports::RequestStatuses> {
    std::sync::Arc::new(accipiter_storage::requests::WorkRequestStatuses::new(
        work,
        owner(),
    ))
}

/// No publication was adopted through the list of adoptions: these tests offer one directly.
pub struct NoAdoptions;

impl accipiter_core::interfaces::AdoptedPublications for NoAdoptions {
    fn by_manifest_id<'a>(
        &'a self,
        _manifest_id: &'a accipiter_core::interfaces::ManifestId,
    ) -> accipiter_core::interfaces::PortFuture<
        'a,
        Result<
            Option<accipiter_core::interfaces::ListedPublication>,
            accipiter_core::interfaces::AdoptionLookupError,
        >,
    > {
        Box::pin(async { Ok(None) })
    }

    fn by_instant(
        &self,
        _at: accipiter_core::UtcTimestamp,
    ) -> accipiter_core::interfaces::PortFuture<
        '_,
        Result<
            Option<accipiter_core::interfaces::ListedPublication>,
            accipiter_core::interfaces::AdoptionLookupError,
        >,
    > {
        Box::pin(async { Ok(None) })
    }
}

/// What the detailed levels of a receipt read over `places` (RCP-5.2a): the audit log, the
/// model versions `model_versions`, and no list of adoptions.
pub fn regeneration(
    places: &'static accipiter_storage::places::Places,
    model_versions: std::sync::Arc<dyn accipiter_core::interfaces::ModelVersions>,
) -> accipiter_core::Regeneration {
    let reader = accipiter_audit::AuditReading::new(
        places.durable(),
        places.seals(),
        std::sync::Arc::new(NoAuditAlarms),
    );
    accipiter_core::Regeneration {
        history: std::sync::Arc::new(reader.with_sealing(sealing())),
        model_versions,
        adoptions: std::sync::Arc::new(NoAdoptions),
    }
}

/// What the audit log of these tests seals with: the invented master key `[0x5a; 32]`.
pub fn sealing() -> accipiter_audit::Sealing {
    accipiter_audit::Sealing::new(
        accipiter_audit::MasterKey::new([0x5a; 32]),
        std::sync::Arc::new(accipiter_core::SystemRandomness::new()),
    )
}
