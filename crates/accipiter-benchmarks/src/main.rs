//! The measurements, by the clock of this machine: `cargo run --release -p accipiter-benchmarks`.
//! The figures depend on the machine and its load: they compare two ways on one machine, and
//! gate nothing.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use accipiter_benchmarks::catalog::{FirstPage, Found};
use accipiter_benchmarks::compilation::{SIMULTANEOUS, Workload};
use accipiter_benchmarks::results::StoredResults;
use accipiter_benchmarks::shape::Shape;
use accipiter_ports::{CompileFailure, SystemClock};

/// The requests measured one after the other, each way.
const REQUESTS: usize = 30;
/// The requests of the first page of the catalog measured one after the other, each way.
const PAGES: usize = 200;
/// The lookups measured one after the other, each way.
const LOOKUPS: usize = 200;

fn main() -> ExitCode {
    let Some(workload) = Workload::of(&Shape::TARGET) else {
        return ExitCode::FAILURE;
    };
    let (Ok(mut text), Some(pages)) = (report(&workload), first_page(&workload)) else {
        return ExitCode::FAILURE;
    };
    text.push_str(&pages);
    let Some(results) = results() else {
        return ExitCode::FAILURE;
    };
    text.push_str(&results);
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

/// The table of the first page of the catalog over `workload`, in milliseconds.
fn first_page(workload: &Workload) -> Option<String> {
    let (clock, page) = (SystemClock::new(), FirstPage::of(workload));
    let mut text = "first page of the catalog over the same model (ms)\n".to_owned();
    for (name, found) in [
        ("model loaded, catalog not in memory", Found::ModelOnly),
        ("catalog in memory", Found::InMemory),
        ("catalog in memory, no changes", Found::Known),
    ] {
        let mut times = page.times(&clock, PAGES, found)?;
        times.sort_unstable();
        let at = |hundredths: usize| times.get(times.len() * hundredths / 100).copied();
        // Writing to a string never fails.
        let _ = writeln!(
            text,
            "{name}: median {}, p99 {}",
            milliseconds(at(50)?),
            milliseconds(at(99)?)
        );
    }
    Some(text)
}

/// The table of what the result cache adds to a request, in milliseconds.
fn results() -> Option<String> {
    let clock = SystemClock::new();
    let mut text = "result cache, by the rows of the result (ms)\n".to_owned();
    for batches in [1, 10, 100] {
        let results = StoredResults::of(batches);
        let median = |mut times: Vec<Duration>| {
            times.sort_unstable();
            times.get(times.len() / 2).copied().map(precise)
        };
        // Writing to a string never fails.
        let _ = writeln!(
            text,
            "{} rows: median of a miss, gathered and stored {}, of a plain copy {}, of a hit {}",
            results.rows(),
            median(results.misses(&clock, LOOKUPS)?)?,
            median(results.copies(&clock, LOOKUPS))?,
            median(results.hits(&clock, LOOKUPS)?)?
        );
    }
    Some(text)
}

fn precise(time: Duration) -> String {
    format!("{:.3}", time.as_secs_f64() * 1_000.0)
}

fn milliseconds(time: Duration) -> String {
    format!("{:.1}", time.as_secs_f64() * 1_000.0)
}
