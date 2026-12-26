//! The replica of the load test: the release programs installed in a directory of their own, one
//! configuration file for one computer (API-2.2a) and invented secrets.

use std::fs::{self, File};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use accipiter_ports::{Clock as _, SystemClock};
use serde_json::{Value, json};

use super::LoadError;
use super::exchange::{Answer, Call, send, text_at};
use super::issuer::{ASSISTANT, BROWSER, LocalIssuer, ROLE};
use super::publication::{DATA_SOURCE, ENVIRONMENT};

/// The worker processes of each of the two lanes.
pub const PROCESSES: u64 = 2;

/// The longest wait for the replica to start, to be ready or to stop.
const PATIENCE: Duration = Duration::from_secs(120);

/// The time between two looks at the replica while it starts or stops.
const LOOK: Duration = Duration::from_millis(50);

/// The places of the replica, each a directory (OPS-2.1).
const PLACES: [&str; 5] = ["durable", "seals", "work", "local", "secrets"];

/// The secrets, each with the digit its invented key of 64 hexadecimal digits repeats.
const SECRETS: [(&str, &str); 5] = [
    ("receipt", "1"),
    ("session", "2"),
    ("seal", "3"),
    ("master", "4"),
    ("owner", "5"),
];

/// A running replica, killed when it is dropped.
pub struct Replica {
    child: Child,
    output: PathBuf,
    seals: PathBuf,
    port: u16,
}

impl Replica {
    /// Starts `program` in `directory` over the Mergus catalog `catalog`, for the users of
    /// `issuer`, and waits until it says that it started.
    ///
    /// # Errors
    ///
    /// [`LoadError`] when it cannot be installed or does not start.
    pub fn start(
        program: &Path,
        directory: &Path,
        catalog: &Path,
        issuer: &LocalIssuer,
    ) -> Result<Self, LoadError> {
        let failed = |error| LoadError::new("start the replica", error);
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(failed)?
            .port();
        for place in PLACES {
            fs::create_dir_all(directory.join(place)).map_err(failed)?;
            restrict(&directory.join(place), 0o700).map_err(failed)?;
        }
        for (name, digit) in SECRETS {
            let file = directory.join("secrets").join(name);
            fs::write(&file, digit.repeat(64)).map_err(failed)?;
            restrict(&file, 0o600).map_err(failed)?;
        }
        let file = directory.join("accipiter.toml");
        let text = configuration(directory, catalog, port, issuer.address());
        fs::write(&file, text).map_err(failed)?;
        let output = directory.join("output");
        let child = Command::new(program)
            .args(["serve", "--config"])
            .arg(&file)
            .current_dir(directory)
            .stdin(Stdio::null())
            .stdout(File::create(&output).map_err(failed)?)
            .stderr(File::create(directory.join("errors")).map_err(failed)?)
            .spawn()
            .map_err(failed)?;
        let mut replica = Self {
            child,
            output,
            seals: directory.join("seals"),
            port,
        };
        replica.wait_until_started()?;
        Ok(replica)
    }

    fn wait_until_started(&mut self) -> Result<(), LoadError> {
        let clock = SystemClock::new();
        let since = clock.now_monotonic();
        loop {
            let output = fs::read_to_string(&self.output).unwrap_or_default();
            if output.contains("\"started\"") {
                return Ok(());
            }
            let ended = self.child.try_wait().ok().flatten().is_some();
            if ended || clock.now_monotonic().duration_since(since) > PATIENCE {
                return Err(LoadError::new("the replica does not start", output));
            }
            std::thread::sleep(LOOK);
        }
    }

    /// The audience of the tokens for this replica.
    #[must_use]
    pub fn resource(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// The answer to `call`.
    ///
    /// # Errors
    ///
    /// [`LoadError`] when there is no whole answer.
    pub fn send(&self, call: &Call<'_>) -> Result<Answer, LoadError> {
        send(self.port, call)
    }

    /// A token of `issuer` for the invented `subject`, a person with the scopes `scope`.
    #[must_use]
    pub fn person(&self, issuer: &LocalIssuer, subject: &str, scope: &str) -> String {
        issuer.token(&self.resource(), subject, BROWSER, scope)
    }

    /// Registers and activates `model`, once the replica has the publication.
    ///
    /// # Errors
    ///
    /// [`LoadError`] with the answer of the step that was refused.
    pub fn activate(&self, model: &str, issuer: &LocalIssuer) -> Result<(), LoadError> {
        let token = self.person(issuer, "administrator", "accipiter:admin");
        let post = |path: &str, body: Option<&str>| -> Result<Value, LoadError> {
            let answer = self.send(&Call {
                method: "POST",
                path,
                token: &token,
                body,
            })?;
            if !(200..300).contains(&answer.status) {
                return Err(LoadError::new(path, answer.json()));
            }
            Ok(answer.json())
        };
        let body = json!({ "model": model }).to_string();
        let entry = post("/v1/admin/models", Some(&body))?;
        let version = text_at(&entry, "/version").unwrap_or_default();
        post(&format!("/v1/admin/models/{version}/propose"), None)?;
        post(&format!("/v1/admin/models/{version}/activate"), None)?;
        Ok(())
    }

    /// Stops the replica as an operator does, and waits for its end (ADM-10.3).
    ///
    /// # Errors
    ///
    /// [`LoadError`] when it does not stop, or stops with another status than 0.
    pub fn stop(mut self) -> Result<(), LoadError> {
        let failed = |error| LoadError::new("stop the replica", error);
        Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .map_err(failed)?;
        let clock = SystemClock::new();
        let since = clock.now_monotonic();
        while clock.now_monotonic().duration_since(since) < PATIENCE {
            if let Some(status) = self.child.try_wait().map_err(failed)? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(LoadError::new("stop the replica", status))
                };
            }
            std::thread::sleep(LOOK);
        }
        Err(LoadError::new("stop the replica", "it does not end"))
    }
}

impl Drop for Replica {
    /// Ends the process, and lets its directory be removed: it made its seal files immutable where
    /// the system allows it (OPS-2.11).
    fn drop(&mut self) {
        // A failure leaves nothing else to do: the process already ended, or no file is immutable.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = Command::new("chattr")
            .args(["-R", "-i"])
            .arg(&self.seals)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Leaves `path` to its owner alone, as the program requires (OPS-4.1), with the mode `mode` where
/// the system has modes.
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    set_mode(&mut permissions, mode);
    fs::set_permissions(path, permissions)
}

/// Gives `permissions` the mode `mode`.
#[cfg(unix)]
fn set_mode(permissions: &mut fs::Permissions, mode: u32) {
    std::os::unix::fs::PermissionsExt::set_mode(permissions, mode);
}

/// Leaves `permissions` as they are: the modes of Unix do not exist.
#[cfg(not(unix))]
fn set_mode(_permissions: &mut fs::Permissions, _mode: u32) {}

/// The configuration of the replica: the lanes `screen` and `agents` with [`PROCESSES`] worker
/// processes each and queues that hold every request of the test, and no result cache, so that
/// every request takes a turn.
fn configuration(directory: &Path, catalog: &Path, port: u16, issuer: &str) -> String {
    let text = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let root = text(directory);
    let place =
        |name: &str| format!("[storage.{name}]\nurl = \"{root}/{name}\"\nmax_bytes = \"2GB\"\n");
    let secret = |name: &str| format!("{{ file = \"{root}/secrets/{name}\" }}");
    let lane = |name: &str| {
        format!(
            "[limits.lanes.{name}]\nworkers = {PROCESSES}\nqueue_length = 1000\n\
             queue_wait_seconds = 600\n"
        )
    };
    [
        format!(
            "business_time_zone = \"America/La_Paz\"\n[deployment]\nexpected_replicas = 1\n\
             [identity]\nresource = \"http://localhost:{port}\"\n[[identity.issuers]]\n\
             id = \"load\"\nissuer = \"{issuer}\"\nroles_claim = \"roles\"\n\
             roles_allow = [\"{ROLE}\"]\nagent_clients = [\"{ASSISTANT}\"]\n\
             max_scopes = [\"accipiter:query\", \"accipiter:audit\", \"accipiter:operate\", \
             \"accipiter:admin\"]\n[doors.api]\nenabled = true\nlisten = \"127.0.0.1:{port}\"\n"
        ),
        "[limits.defaults]\ntimeout_seconds = 120\nmax_rows = 1000\nmax_result_bytes = \"16MB\"\n\
         requests_per_minute = 10000\nconcurrent_requests = 200\nworkers = 1\n\
         worker_memory = \"512MB\"\nworker_threads = 1\nworker_temp = \"512MB\"\n"
            .to_owned(),
        lane("screen"),
        lane("agents"),
        format!(
            "[mergus]\ncatalog_url = \"{}\"\nenvironment = \"{ENVIRONMENT}\"\n\
             [executors.duckdb.sources.{DATA_SOURCE}]\n",
            text(catalog)
        ),
        ["durable", "seals", "work"].map(place).concat(),
        format!("[storage.local_temp]\npath = \"{root}/local\"\nmax_bytes = \"4GB\"\n"),
        format!("[storage]\nowner_digest_key = {}\n", secret("owner")),
        format!("[receipts]\nsigning_key = {}\n", secret("receipt")),
        format!("[sessions]\nsigning_key = {}\n", secret("session")),
        format!(
            "[audit]\nretention_days = 30\nsealed_key = {}\nseal_signing_key = {}\n",
            secret("master"),
            secret("seal")
        ),
    ]
    .concat()
}
