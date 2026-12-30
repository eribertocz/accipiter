//! A running `accipiter serve` of an [`Installation`]: the real binary in a process of its own,
//! stopped with a real signal (ADM-10.3), and what it wrote on its two streams.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_core::{Clock as _, MonotonicInstant, SystemClock};

use super::PROFILE_FILE;
use super::installation::{Installation, platform};

/// The longest wait for a step that takes a moment.
const PATIENCE: Duration = Duration::from_secs(30);

/// The longest wait for a start, which launches a worker process to read the time zones: many
/// seconds on the slowest runners of the platforms.
const START: Duration = Duration::from_secs(120);

/// Held while a replica starts: starts launched together only slow one another down.
static STARTING: Mutex<()> = Mutex::new(());

/// The time since an instant, by the clock of the workspace (ENG-4.2).
pub struct Stopwatch {
    clock: SystemClock,
    since: MonotonicInstant,
}

impl Stopwatch {
    /// Counts from now.
    pub fn start() -> Self {
        let clock = SystemClock::new();
        let since = clock.now_monotonic();
        Self { clock, since }
    }

    /// The time since the start.
    pub fn elapsed(&self) -> Duration {
        self.clock.now_monotonic().duration_since(self.since)
    }
}

/// A started replica. Dropped while it runs, it is killed.
pub struct Served {
    child: Child,
    address: SocketAddr,
    streams: PathBuf,
}

/// How a replica ended.
pub struct Ended {
    /// Its exit status.
    pub status: Option<i32>,
    /// The time from the signal to its end.
    pub took: Duration,
    /// Everything it wrote on standard output.
    pub stdout: String,
    /// Everything it wrote on standard error.
    pub stderr: String,
}

impl Served {
    /// Starts `accipiter serve` of `installation` in the directory `directory`, with its streams
    /// in files of the installation, and waits until it answers.
    pub fn start_in(installation: &Installation, directory: &Path) -> Self {
        Self::start_with(installation, directory, &[])
    }

    /// [`Self::start_in`], with the environment variables `variables` and, when the coverage check
    /// measures the run, [`PROFILE_FILE`].
    pub fn start_with(
        installation: &Installation,
        directory: &Path,
        variables: &[(&str, &str)],
    ) -> Self {
        let streams = installation.root().join("streams");
        std::fs::create_dir_all(&streams).expect("the directory of the streams is created");
        let stream = |name: &str| File::create(streams.join(name)).expect("the stream is created");
        let mut command = Command::new(installation.program());
        command
            .args(["serve", "--config"])
            .arg(installation.configuration_file())
            .current_dir(directory)
            .env_clear()
            .envs(platform())
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .stdout(stream("stdout"))
            .stderr(stream("stderr"));
        if let Some(profile) = std::env::var_os(PROFILE_FILE) {
            command.env(PROFILE_FILE, profile);
        }
        in_own_group(&mut command);
        let _turn = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut served = Self {
            child: command.spawn().expect("the binary runs"),
            address: installation.address,
            streams,
        };
        served.wait_until_started();
        served
    }

    /// [`Served::start_in`] the directory of the installation.
    pub fn start(installation: &Installation) -> Self {
        Self::start_in(installation, installation.root())
    }

    /// The identifier of its process.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    fn wait_until_started(&mut self) {
        let since = Stopwatch::start();
        while !self.stream("stdout").contains("\"started\"") {
            let ended = self.child.try_wait().expect("the process is asked");
            assert!(
                ended.is_none() && since.elapsed() < START,
                "it does not start: {}{}",
                self.stream("stdout"),
                self.stream("stderr")
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What it wrote so far on the stream `name`.
    fn stream(&self, name: &str) -> String {
        std::fs::read_to_string(self.streams.join(name)).expect("the stream is UTF-8")
    }

    /// A connection to its door on which `text` was sent.
    pub fn send(&self, text: &str) -> TcpStream {
        let mut stream = TcpStream::connect(self.address).expect("the door accepts");
        stream
            .set_read_timeout(Some(PATIENCE))
            .expect("the timeout is set");
        stream
            .write_all(text.as_bytes())
            .expect("the request is sent");
        stream
    }

    /// The whole answer to `text`, a request that closes its connection.
    pub fn exchange(&self, text: &str) -> String {
        answer(self.send(text))
    }

    /// Whether the door refuses a new connection.
    pub fn refuses(&self) -> bool {
        TcpStream::connect_timeout(&self.address, Duration::from_secs(2)).is_err()
    }

    /// Sends it the signal that stops it: SIGTERM, or `CTRL_BREAK_EVENT` on Windows. Gives the
    /// time since it was sent, without that of the program that sends it, which is of seconds on
    /// Windows.
    pub fn signal(&self) -> Stopwatch {
        send_stop(self.child.id());
        Stopwatch::start()
    }

    /// Waits until it wrote `message` on standard output.
    pub fn wait_for(&self, message: &str) {
        let since = Stopwatch::start();
        while !self.stream("stdout").contains(&format!("\"{message}\"")) {
            assert!(since.elapsed() < PATIENCE, "it does not write {message}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for its end after the signal that [`Self::signal`] sent.
    pub fn ended(mut self, signaled: &Stopwatch) -> Ended {
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("the process is asked") {
                break status;
            }
            assert!(
                signaled.elapsed() < Duration::from_secs(40),
                "it does not stop"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        Ended {
            status: status.code(),
            took: signaled.elapsed(),
            stdout: self.stream("stdout"),
            stderr: self.stream("stderr"),
        }
    }

    /// Stops it with one signal and waits for its end.
    pub fn stop(self) -> Ended {
        let signaled = self.signal();
        self.ended(&signaled)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Everything the peer of `stream` sends until it closes the connection.
pub fn answer(mut stream: TcpStream) -> String {
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

/// The process of `command` in the process group of the tests: a signal is sent to it alone.
#[cfg(unix)]
fn in_own_group(_command: &mut Command) {}

/// The process of `command` in a group of its own, to which `CTRL_BREAK_EVENT` is sent.
#[cfg(windows)]
fn in_own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    /// `CREATE_NEW_PROCESS_GROUP` of the Windows API.
    const NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(NEW_PROCESS_GROUP);
}

/// Sends SIGTERM to the process `id`, through `kill`: the tests use no unsafe code.
#[cfg(unix)]
pub fn send_stop(id: u32) {
    let status = Command::new("kill")
        .args(["-TERM", &id.to_string()])
        .status()
        .expect("kill runs");
    assert!(status.success());
}

/// Sends `CTRL_BREAK_EVENT` to the process group `id`, through a call of the Windows API that
/// PowerShell makes on the console it shares with the tests: the tests use no unsafe code.
#[cfg(windows)]
pub fn send_stop(id: u32) {
    let script = format!(
        "$k = Add-Type -PassThru -Name K -Namespace N -MemberDefinition \
         '[DllImport(\"kernel32.dll\")] public static extern bool \
         GenerateConsoleCtrlEvent(uint type, uint group);'; \
         if (-not $k::GenerateConsoleCtrlEvent(1, {id})) {{ exit 1 }}"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .expect("PowerShell runs");
    assert!(status.success());
}
