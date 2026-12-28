//! A replica installed on this machine as an installer leaves it (ADM-10): the two binaries in
//! one directory, one configuration file, local places, and one file per secret outside any
//! secrets directory. Its Mergus catalog refuses connections, so it serves without a publication
//! (API-9.2a).

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{MERGUS_CATALOG, Run, Scratch, fixtures, install_executable, restrict, run_program};

/// The invented private seeds of the three signing keys, as 64 hexadecimal digits (ADM-10.6).
pub const RECEIPT_SEED: &str = "1111111111111111111111111111111111111111111111111111111111111111";
pub const SESSION_SEED: &str = "2222222222222222222222222222222222222222222222222222222222222222";
pub const SEAL_SEED: &str = "3333333333333333333333333333333333333333333333333333333333333333";
/// The invented master key of the audit log, as 64 hexadecimal digits.
pub const MASTER_KEY: &str = "4444444444444444444444444444444444444444444444444444444444444444";
/// The invented owner digest key, as 64 hexadecimal digits (OPS-2.14a).
pub const OWNER_KEY: &str = "5555555555555555555555555555555555555555555555555555555555555555";
/// The key of [`RECEIPT_SEED`] in PKCS#8 PEM.
pub const RECEIPT_PEM: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIBERERERERERERERERERERERERERERERERERERERERER\n\
-----END PRIVATE KEY-----\n";

/// The keys that name a secret, the file of each, and its content.
const SECRETS: [(&str, &str); 6] = [
    ("mergus", "invented-access-key\ninvented-secret-key\n"),
    ("receipt", RECEIPT_SEED),
    ("session", SESSION_SEED),
    ("seal", SEAL_SEED),
    ("master", MASTER_KEY),
    ("owner", OWNER_KEY),
];

/// An installed replica and its directory.
pub struct Installation {
    scratch: Scratch,
    program: PathBuf,
    /// The address of its door.
    pub address: SocketAddr,
    /// The text of its configuration, which [`Installation::configure`] writes.
    pub configuration: String,
}

/// The first of the ports the tests listen on, and how many they are: below the ports the system
/// gives by itself, to a connection or to a listener on port 0, on every platform of the tests
/// (from 32768 on Linux and from 49152 on macOS and Windows).
const PORTS: (u16, u16) = (20_000, 12_000);

/// The ports set apart for one test program, so that two that run at once start apart.
const PORTS_OF_A_PROGRAM: u32 = 64;

/// A free local address for one test. No other program is given its port before the test, or the
/// replica it starts, listens on it, and no other test of this program takes it: each port is
/// looked at once.
pub fn free_address() -> SocketAddr {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let (first, count) = PORTS;
    let start = std::process::id().wrapping_mul(PORTS_OF_A_PROGRAM);
    for _ in 0..count {
        let place = start.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed)) % u32::from(count);
        let port = first + u16::try_from(place).expect("it is below the count");
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        if TcpListener::bind(address).is_ok() {
            return address;
        }
    }
    panic!("no port of the tests is free");
}

/// `path` as the text of a configuration: with `/` on every platform.
pub fn text_of(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl Installation {
    /// An installation named after its test, whose door listens on a free local port in
    /// `upstream` mode and issues development tokens, and whose configuration is written.
    pub fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        for directory in ["files", "durable", "seals", "work", "local"] {
            let path = scratch.path().join(directory);
            std::fs::create_dir_all(&path).expect("the directory is created");
            restrict(&path, 0o700);
        }
        let program = installed_with_worker(scratch.path());
        let address = free_address();
        let configuration = configuration(scratch.path(), address);
        let installation = Self {
            scratch,
            program,
            address,
            configuration,
        };
        for (name, content) in SECRETS {
            installation.write_secret(name, content);
        }
        installation.configure();
        installation
    }

    /// An installation whose configuration holds only the keys an installer writes (ADM-10.12),
    /// without the section of the Mergus catalog: production, one issuer that refuses
    /// connections, and the door with its own certificate.
    pub fn minimal(name: &str) -> Self {
        let mut installation = Self::new(name);
        let key = std::fs::read_to_string(fixtures().join("tls-key.pem")).expect("it is read");
        installation.write_secret("tls", &key);
        installation.configuration = minimal(installation.root(), installation.address);
        installation.configure();
        installation
    }

    /// The directory of the installation.
    pub fn root(&self) -> &Path {
        self.scratch.path()
    }

    /// The installed `accipiter`.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// The path of its configuration file.
    pub fn configuration_file(&self) -> PathBuf {
        self.root().join("accipiter.toml")
    }

    /// The path of the file of the secret `name`.
    pub fn secret_file(&self, name: &str) -> PathBuf {
        self.root().join("files").join(name)
    }

    /// Writes `content` to the file of the secret `name`, readable by its owner only.
    pub fn write_secret(&self, name: &str, content: &str) {
        let file = self.secret_file(name);
        std::fs::write(&file, content).expect("the secret is written");
        restrict(&file, 0o600);
    }

    /// Replaces `from`, which the configuration holds, by `to`, and writes it.
    pub fn change(&mut self, from: &str, to: &str) {
        assert!(self.configuration.contains(from), "{from}");
        self.configuration = self.configuration.replace(from, to);
        self.configure();
    }

    /// Writes the configuration file.
    pub fn configure(&self) {
        self.scratch.write("accipiter.toml", &self.configuration);
    }

    /// Runs `accipiter` with `arguments` in the directory of the installation, until it exits.
    pub fn run(&self, arguments: &[&str]) -> Run {
        run_program(&self.program, self.root(), arguments, &platform())
    }
}

impl Drop for Installation {
    /// Lets the directory be removed: the replica made its seal files immutable where the system
    /// allows it (OPS-2.11).
    fn drop(&mut self) {
        let (program, flag) = if cfg!(target_os = "macos") {
            ("chflags", "nouchg")
        } else {
            ("chattr", "-i")
        };
        let _ = Command::new(program)
            .args(["-R", flag])
            .arg(self.root().join("seals"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// The only variables a program of the tests is given: `SystemRoot`, without which Windows cannot
/// open a socket.
pub fn platform() -> Vec<(&'static str, &'static str)> {
    if cfg!(windows) {
        vec![("SystemRoot", "C:\\Windows")]
    } else {
        Vec::new()
    }
}

/// The two binaries in the directory `bin` of `directory`. The worker is the one built with the
/// workspace; a build of this crate alone has none, and an empty file takes its place, which
/// only a query would start.
fn installed_with_worker(directory: &Path) -> PathBuf {
    let program = super::installed(directory, true);
    let name = format!("accipiter-worker{}", std::env::consts::EXE_SUFFIX);
    let built = Path::new(env!("CARGO_BIN_EXE_accipiter")).with_file_name(&name);
    if built.is_file() {
        let worker = program.with_file_name(&name);
        std::fs::remove_file(&worker).expect("the empty worker file is removed");
        install_executable(&built, &worker);
    }
    program
}

/// The configuration of an installation at `root` whose door listens on `address`: every secret
/// is `{ file = … }`, and there is no `secrets.directory` (ADM-10.5).
fn configuration(root: &Path, address: SocketAddr) -> String {
    let root = text_of(root);
    let place =
        |name: &str| format!("[storage.{name}]\nurl = \"{root}/{name}\"\nmax_bytes = \"1GB\"\n");
    let file = |name: &str| format!("{{ file = \"{root}/files/{name}\" }}");
    let catalog = MERGUS_CATALOG.replace("\"secret:mergus_catalog_read\"", &file("mergus"));
    [
        "business_time_zone = \"America/La_Paz\"\nenvironment = \"development\"\n".to_owned(),
        "[deployment]\nexpected_replicas = 1\n".to_owned(),
        "[identity]\nresource = \"https://a.test.example\"\ndev_issuer = true\n".to_owned(),
        format!(
            "[doors.api]\nenabled = true\nlisten_address = \"{}\"\nlisten_port = {}\n",
            address.ip(),
            address.port()
        ),
        super::GENERAL_LIMITS.to_owned(),
        catalog,
        place("durable"),
        place("seals"),
        place("work"),
        format!("[storage.local_temp]\npath = \"{root}/local\"\nmax_bytes = \"1GB\"\n"),
        format!("[storage]\nowner_digest_key = {}\n", file("owner")),
        format!("[receipts]\nsigning_key = {}\n", file("receipt")),
        format!(
            "[audit]\nretention_days = 1825\nconfirm_timeout_ms = 30000\nsealed_key = {}\n\
             seal_signing_key = {}\n",
            file("master"),
            file("seal")
        ),
        format!("[sessions]\nsigning_key = {}\n", file("session")),
    ]
    .concat()
}

/// The configuration of [`Installation::minimal`].
fn minimal(root: &Path, address: SocketAddr) -> String {
    let root = text_of(root);
    let fixtures = text_of(&fixtures());
    let place = |name: &str| format!("[storage.{name}]\nurl = \"{root}/{name}\"\n");
    let file = |name: &str| format!("{{ file = \"{root}/files/{name}\" }}");
    [
        format!(
            "[identity]\nresource = \"https://a.test.example\"\n\
             tls_trust_bundle = \"{fixtures}/trust-authority.pem\"\n"
        ),
        "[[identity.issuers]]\nid = \"company\"\nissuer = \"https://127.0.0.1:9\"\n\
         roles_claim = \"roles\"\nmax_scopes = [\"accipiter:query\"]\n"
            .to_owned(),
        format!(
            "[doors.api]\nlisten_address = \"{}\"\nlisten_port = {}\n",
            address.ip(),
            address.port()
        ),
        format!(
            "[doors.api.tls]\ncertificate = \"{fixtures}/tls-certificate.pem\"\n\
             private_key = {}\n",
            file("tls")
        ),
        place("durable"),
        place("seals"),
        place("work"),
        format!("[storage.local_temp]\npath = \"{root}/local\"\n"),
        format!("[storage]\nowner_digest_key = {}\n", file("owner")),
        format!("[receipts]\nsigning_key = {}\n", file("receipt")),
        format!(
            "[audit]\nsealed_key = {}\nseal_signing_key = {}\n",
            file("master"),
            file("seal")
        ),
        format!("[sessions]\nsigning_key = {}\n", file("session")),
    ]
    .concat()
}
