//! The measurements, by the clock of this machine: `cargo run --release -p accipiter-benchmarks`.
//! The figures depend on the machine and its load: they compare two ways on one machine, and
//! gate nothing.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use accipiter_benchmarks::compilation::{SIMULTANEOUS, Workload};
use accipiter_benchmarks::shape::Shape;
use accipiter_ports::{CompileFailure, SystemClock};

/// The requests measured one after the other, each way.
const REQUESTS: usize = 30;

fn main() -> ExitCode {
    let Some(workload) = Workload::of(&Shape::TARGET) else {
        return ExitCode::FAILURE;
    };
    let Ok(text) = report(&workload) else {
        return ExitCode::FAILURE;
    };
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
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

fn milliseconds(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1_000.0)
}
