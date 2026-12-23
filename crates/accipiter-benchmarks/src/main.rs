//! The measurements, by the clock of this machine: `cargo run --release -p accipiter-benchmarks`.
//! The figures depend on the machine and its load: they compare two ways on one machine, and
//! gate nothing.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use accipiter_benchmarks::compilation::{SIMULTANEOUS, Workload};
use accipiter_benchmarks::search::{Searched, TYPICAL, most_expensive};
use accipiter_benchmarks::shape::Shape;
use accipiter_ports::{CompileFailure, SystemClock};

/// The requests measured one after the other, each way.
const REQUESTS: usize = 30;
/// The searches measured one after the other, of each text: enough for the 99th percentile.
const SEARCHES: usize = 200;

fn main() -> ExitCode {
    // Each table is written once it is measured: the compilations take minutes.
    if written(search_report()).is_some() && written(compilation_report()).is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Writes `report` to the standard output; `None` without a report or if it cannot be written.
fn written(report: Option<String>) -> Option<()> {
    std::io::stdout().lock().write_all(report?.as_bytes()).ok()
}

/// The table of the compilations over the model.
fn compilation_report() -> Option<String> {
    report(&Workload::of(&Shape::TARGET)?).ok()
}

/// The table of the measurements over `workload`, in milliseconds.
fn report(workload: &Workload) -> Result<String, CompileFailure> {
    let (clock, shape) = (SystemClock::new(), Shape::TARGET);
    let mut text = format!(
        "compile over {} metrics, {} fields, {} datasets, {} relationships (ms)\n",
        shape.total_metrics(),
        shape.total_fields(),
        shape.datasets(),
        shape.relationships()
    );
    for (name, kept) in [
        ("model loaded by each request", false),
        ("model kept", true),
    ] {
        let mut times = workload.alone(&clock, REQUESTS, kept)?;
        times.sort_unstable();
        let median = times.get(times.len() / 2).copied().unwrap_or_default();
        let slowest = times.last().copied().unwrap_or_default();
        let together = workload.together(&clock, kept)?;
        // Writing to a string never fails.
        let _ = writeln!(
            text,
            "{name}: median {}, slowest {}, {SIMULTANEOUS} at once {}",
            milliseconds(median),
            milliseconds(slowest),
            milliseconds(together)
        );
    }
    Ok(text)
}

/// The table of the searches over the catalog of the model, in milliseconds; `None` if a text is
/// refused.
fn search_report() -> Option<String> {
    let clock = SystemClock::new();
    let searched = Searched::of(&Shape::TARGET);
    let mut report = format!("search over {} elements (ms)\n", searched.elements());
    for (name, text) in [
        ("typical text", TYPICAL),
        ("most expensive text", &most_expensive()),
    ] {
        let (mut times, steps) = searched.times(&clock, text, SEARCHES).ok()?;
        times.sort_unstable();
        let at = |percent: usize| times.get(times.len() * percent / 100);
        let _ = writeln!(
            report,
            "{name}: median {}, 99th percentile {}, {steps} steps",
            milliseconds(at(50).copied()?),
            milliseconds(at(99).copied()?),
        );
    }
    Some(report)
}

fn milliseconds(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1_000.0)
}
