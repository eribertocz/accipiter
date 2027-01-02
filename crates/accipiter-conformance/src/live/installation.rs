//! The directory of a replica, as an installer leaves it (ADM-10): its places, its secrets and
//! its configuration file, for its owner alone.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use accipiter_contracts::base64::encode_url;

use crate::failure::Failure;

/// The places of the replica, each a directory (OPS-2.1), and that of its secrets.
const PLACES: [&str; 5] = ["durable", "seals", "work", "local", "secrets"];

/// The secret of the results of the jobs, whose key is in base64url (OPS-4.1a).
const JOBS: &str = "jobs";

/// The secrets, each with the digit that its invented key of 64 hexadecimal digits repeats.
const SECRETS: [(&str, &str); 5] = [
    ("receipt", "1"),
    ("session", "2"),
    ("seal", "3"),
    ("master", "4"),
    ("owner", "5"),
];

/// The directory of one replica, removed when it is dropped.
#[derive(Debug)]
pub struct Installation {
    root: PathBuf,
}

impl Installation {
    /// A new installation at `root`, in place of any that an interrupted run left there.
    ///
    /// # Errors
    ///
    /// [`Failure`] when a directory or a file cannot be written.
    pub fn new(root: PathBuf) -> Result<Self, Failure> {
        let installation = Self { root };
        installation.remove();
        let failed = |error| Failure::new("install the replica", error);
        for place in PLACES {
            let place = installation.root.join(place);
            fs::create_dir_all(&place).map_err(failed)?;
            restrict(&place, 0o700).map_err(failed)?;
        }
        for (_, file, text) in installation.secrets() {
            fs::write(&file, text).map_err(failed)?;
            restrict(&file, 0o600).map_err(failed)?;
        }
        Ok(installation)
    }

    /// The directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The text of each secret of the replica, which appears nowhere outside its file (AUD-1.4).
    pub fn secret_texts(&self) -> impl Iterator<Item = String> {
        self.secrets().map(|(_, _, text)| text)
    }

    /// The name, the file and the text of each secret.
    fn secrets(&self) -> impl Iterator<Item = (&'static str, PathBuf, String)> {
        let directory = self.root.join("secrets");
        let secrets = SECRETS.map(|(name, digit)| (name, digit.repeat(64)));
        let secrets = secrets.into_iter().chain([(JOBS, encode_url(&[0x5a; 32]))]);
        secrets.map(move |(name, text)| (name, directory.join(name), text))
    }

    /// Writes the configuration file and returns its path.
    ///
    /// # Errors
    ///
    /// [`Failure`] when it cannot be written.
    pub fn configure(&self, text: &str) -> Result<PathBuf, Failure> {
        let file = self.root.join("accipiter.toml");
        fs::write(&file, text).map_err(|error| Failure::new("write the configuration", error))?;
        Ok(file)
    }

    /// Removes the directory. The replica made its seal files immutable where the system allows
    /// it (OPS-2.11).
    fn remove(&self) {
        if !self.root.exists() {
            return;
        }
        let (program, flag) = if cfg!(target_os = "macos") {
            ("chflags", "nouchg")
        } else {
            ("chattr", "-i")
        };
        // A failure leaves nothing else to do: no file is immutable, or the directory stays.
        let _ = Command::new(program)
            .args(["-R", flag])
            .arg(self.root.join("seals"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Leaves `path` to its owner alone, as the program requires (OPS-4.1), with the mode `mode`
/// where the system has modes.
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
