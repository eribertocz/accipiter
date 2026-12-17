//! Temporary measurements of issue 326: where the start time of a serve goes. Each line goes
//! straight to the standard error, which the test harness does not capture.

use std::io::Write as _;

use accipiter_core::{Clock, SystemClock};

/// Writes one measurement line.
pub(super) fn line(text: &str) {
    let _ = writeln!(std::io::stderr(), "measure-326 {text}");
}

/// Runs `work` and writes how long it took under `name`.
pub(super) fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let clock = SystemClock::new();
    let start = clock.now_monotonic();
    let value = work();
    let elapsed = clock.now_monotonic().duration_since(start);
    line(&format!("{name} {} ms", elapsed.as_millis()));
    value
}
