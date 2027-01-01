//! The injected clock of a run (CFS-3.11), and the real waits of the runner.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use accipiter_ports::{Clock as _, SystemClock};

use crate::clock::SECOND;
use crate::failure::Failure;

/// The environment variable that names the file of the clock, which
/// `crates/accipiter-conformance/clock/injected.rs` reads.
pub const FILE_VARIABLE: &str = "ACCIPITER_CONFORMANCE_CLOCK";

/// The longest wait for something the replica does by itself.
const PATIENCE: Duration = Duration::from_secs(60);

/// The time between two looks.
const LOOK: Duration = Duration::from_millis(25);

/// The clock of the program under test: it stands still until the case advances it.
#[derive(Debug)]
pub struct InjectedClock {
    file: PathBuf,
    start: i128,
    advanced: Duration,
}

impl InjectedClock {
    /// The clock at `start`, in nanoseconds since the Unix epoch, kept in `file`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the file cannot be written.
    pub fn at(start: i128, file: PathBuf) -> Result<Self, Failure> {
        let clock = Self {
            file,
            start,
            advanced: Duration::ZERO,
        };
        clock.write()?;
        Ok(clock)
    }

    /// The file it is kept in.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The instant now, in nanoseconds since the Unix epoch.
    #[must_use]
    pub fn now(&self) -> i128 {
        let advanced = i128::try_from(self.advanced.as_nanos()).unwrap_or(i128::MAX);
        self.start.saturating_add(advanced)
    }

    /// The instant now, in whole seconds since the Unix epoch.
    #[must_use]
    pub fn seconds(&self) -> i128 {
        self.now().div_euclid(SECOND)
    }

    /// Moves it `seconds` forward.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the file cannot be written.
    pub fn advance(&mut self, seconds: u32) -> Result<(), Failure> {
        self.advanced += Duration::from_secs(u64::from(seconds));
        self.write()
    }

    /// Writes the file in one step, so that no reader sees a part of it.
    fn write(&self) -> Result<(), Failure> {
        let text = format!("{} {}", self.now(), self.advanced.as_nanos());
        let new = self.file.with_extension("new");
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &self.file))
            .map_err(|error| Failure::new("write the clock", error))
    }
}

/// Looks until `look` finds something, for as long as the runner waits for what the replica does
/// by itself. The wait is real time: it decides no result, only when one is missing.
///
/// # Errors
///
/// The failure of `look`, or that `what` did not happen.
pub fn wait_for<T>(
    what: &str,
    look: impl FnMut() -> Result<Option<T>, Failure>,
) -> Result<T, Failure> {
    let missing = || Failure::new(format!("see {what}"), "it does not happen");
    wait_at_most(PATIENCE, look)?.ok_or_else(missing)
}

/// As [`wait_for`], for `patience` at most; `None` when nothing was found.
///
/// # Errors
///
/// The failure of `look`.
pub fn wait_at_most<T>(
    patience: Duration,
    mut look: impl FnMut() -> Result<Option<T>, Failure>,
) -> Result<Option<T>, Failure> {
    let clock = SystemClock::new();
    let since = clock.now_monotonic();
    loop {
        let found = look()?;
        if found.is_some() || clock.now_monotonic().duration_since(since) > patience {
            return Ok(found);
        }
        std::thread::sleep(LOOK);
    }
}
