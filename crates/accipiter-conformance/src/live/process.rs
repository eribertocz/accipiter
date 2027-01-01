//! The process of the program under test, and its technical log.

use std::fs::{self, File};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::time::{FILE_VARIABLE, wait_for};
use crate::failure::Failure;

/// What the program says on its standard output once it serves.
const STARTED: &str = "\"started\"";

/// The files of the two outputs of the program, which together are its technical log.
const OUTPUTS: [&str; 2] = ["output", "errors"];

/// A running program, killed when it is dropped.
#[derive(Debug)]
pub struct Process {
    child: Child,
    directory: PathBuf,
}

impl Process {
    /// Starts `program` in `directory` with the configuration `configuration` and the clock of
    /// `clock`, and waits until it says that it started. It is given no other variable of the
    /// environment of the runner.
    ///
    /// # Errors
    ///
    /// [`Failure`] with the end of its log when it does not start.
    pub fn start(
        program: &Path,
        directory: &Path,
        configuration: &Path,
        clock: &Path,
    ) -> Result<Self, Failure> {
        let failed = |error| Failure::new(format!("start {}", program.display()), error);
        let output = |name: &str| File::create(directory.join(name)).map_err(failed);
        let [out, errors] = OUTPUTS;
        let mut command = Command::new(program);
        command
            .args(["serve", "--config"])
            .arg(configuration)
            .current_dir(directory)
            .env_clear()
            .env(FILE_VARIABLE, clock)
            .stdin(Stdio::null())
            .stdout(output(out)?)
            .stderr(output(errors)?);
        // Without it Windows cannot open a socket.
        if let Some(system) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system);
        }
        let mut process = Self {
            child: command.spawn().map_err(failed)?,
            directory: directory.to_path_buf(),
        };
        wait_for("the replica start", || process.has_started())?;
        Ok(process)
    }

    /// Whether the program said that it serves.
    fn has_started(&mut self) -> Result<Option<()>, Failure> {
        let log = self.log();
        if log.contains(STARTED) {
            return Ok(Some(()));
        }
        match self.child.try_wait() {
            Ok(None) => Ok(None),
            _ => Err(Failure::new("start the replica", log.trim_end())),
        }
    }

    /// The technical log until now: what the program wrote to its two outputs.
    #[must_use]
    pub fn log(&self) -> String {
        let read = |name| fs::read(self.directory.join(name)).unwrap_or_default();
        let [out, errors] = OUTPUTS.map(read);
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        text(&out) + &text(&errors)
    }

    /// Ends every process that the program started, which are its workers, without any warning.
    ///
    /// # Errors
    ///
    /// [`Failure`] when there is none or the system has no `pkill`.
    pub fn kill_workers(&self) -> Result<(), Failure> {
        let parent = self.child.id().to_string();
        let ended = Command::new("pkill")
            .args(["-KILL", "-P", &parent])
            .status()
            .map_err(|error| Failure::new("kill the workers", error))?;
        if ended.success() {
            Ok(())
        } else {
            Err(Failure::new("kill the workers", "none is running"))
        }
    }

    /// Stops the program as an operator does, and waits for its end (ADM-10.3), at which it
    /// sends the telemetry it still has.
    ///
    /// # Errors
    ///
    /// [`Failure`] when it does not stop.
    pub fn stop(&mut self) -> Result<(), Failure> {
        let failed = |error| Failure::new("stop the replica", error);
        let program = self.child.id().to_string();
        Command::new("kill")
            .args(["-TERM", &program])
            .status()
            .map_err(failed)?;
        wait_for("the replica stop", || {
            let ended = self.child.try_wait().map_err(failed)?;
            Ok(ended.map(|_status| ()))
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // A failure leaves nothing else to do: the process already ended.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A free port of this machine. The listener that found it is closed before the replica listens
/// on it, so another program could take it in between; the replica then does not start.
///
/// # Errors
///
/// [`Failure`] when there is none.
pub fn free_port() -> Result<u16, Failure> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| Failure::new("find a free port", error))
}
