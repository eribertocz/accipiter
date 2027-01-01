//! The clock of the program that the conformance suite runs (CFS-3.11).
//!
//! It is part of no crate: `scripts/ci/conformance_program.py` puts it in the place of
//! `crates/accipiter-ports/src/clock/system.rs` in a copy of the sources, whose own file stays
//! beside it as `system/real.rs`, and builds the program from that copy. The workspace, and so the
//! release, never holds it.
//!
//! The UTC time stands still at the instant the case gives, and moves only when the runner writes
//! another one. The monotonic time passes as that of the system, so that a wait of the program
//! ends, and jumps with every advance of the case.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use super::{Clock, MonotonicInstant, UtcTimestamp};

mod real;

/// The environment variable that names the file of the clock: the instant now and the time
/// advanced since the start of the case, each in whole nanoseconds, separated by a space.
const FILE_VARIABLE: &str = "ACCIPITER_CONFORMANCE_CLOCK";

/// The clock of the case.
#[derive(Debug, Default)]
pub struct SystemClock {
    real: real::SystemClock,
}

impl SystemClock {
    /// Creates the clock of the case, whose monotonic origin is now.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl Clock for SystemClock {
    fn now_utc(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(reading().0)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        let passed = self.real.now_monotonic().since_origin();
        MonotonicInstant::from_origin(passed + reading().1)
    }
}

/// The instant now and the time advanced. Without a file that holds both it is the Unix epoch, at
/// which no case passes, so that a runner that lost its file is seen.
fn reading() -> (i128, Duration) {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    let file = FILE.get_or_init(|| std::env::var_os(FILE_VARIABLE).map(PathBuf::from));
    let text = file.as_ref().and_then(|file| std::fs::read_to_string(file).ok());
    text.as_deref().and_then(parsed).unwrap_or_default()
}

/// The instant and the advance that `text` holds.
fn parsed(text: &str) -> Option<(i128, Duration)> {
    let (now, advanced) = text.trim().split_once(' ')?;
    Some((now.parse().ok()?, Duration::from_nanos(advanced.parse().ok()?)))
}
