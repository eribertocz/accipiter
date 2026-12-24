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
use accipiter_benchmarks::search::{Searched, TYPICAL, elements, most_expensive};
use accipiter_benchmarks::shape::Shape;
use accipiter_ports::{CompileFailure, SystemClock};

/// The requests measured one after the other, each way.
const REQUESTS: usize = 30;
/// The requests of the first page of the catalog measured one after the other, each way.
const PAGES: usize = 200;
/// The searches measured one after the other, of each text.
const SEARCHES: usize = 200;
/// The lookups measured one after the other, each way.
const LOOKUPS: usize = 200;

fn main() -> ExitCode {
    // Each table is written once it is measured: the compilations take minutes.
    let measured = || {
        let workload = Workload::of(&Shape::TARGET)?;
        written(search_report(&workload))?;
        written(first_page(&workload))?;
        written(results())?;
        written(report(&workload).ok())
    };
    if measured().is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Writes `report` to the standard output; `None` without a report or if it cannot be written.
fn written(report: Option<String>) -> Option<()> {
    std::io::stdout().lock().write_all(report?.as_bytes()).ok()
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

/// The table of the searches over the catalog of a model as that of `workload`, in milliseconds.
fn search_report(workload: &Workload) -> Option<String> {
    let clock = SystemClock::new();
    let searched = Searched::of(workload, &Shape::TARGET)?;
    let mut report = format!("search over {} elements (ms)\n", elements(&Shape::TARGET));
    let expensive: &str = &most_expensive();
    for (name, text, count) in [
        (
            "first search of a catalog, the most expensive text",
            expensive,
            1,
        ),
        ("typical text", TYPICAL, SEARCHES),
        ("most expensive text", expensive, SEARCHES),
    ] {
        let mut times = searched.times(&clock, text, count)?;
        times.sort_unstable();
        // Writing to a string never fails.
        let _ = writeln!(report, "{name}: {}", summary(&times)?);
    }
    Some(report)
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
        // Writing to a string never fails.
        let _ = writeln!(text, "{name}: {}", summary(&times)?);
    }
    Some(text)
}

/// The median and the 99th percentile of `times`, which are sorted.
fn summary(times: &[Duration]) -> Option<String> {
    let at = |hundredths: usize| times.get(times.len() * hundredths / 100).copied();
    let (median, slow) = (milliseconds(at(50)?), milliseconds(at(99)?));
    Some(format!("median {median}, p99 {slow}"))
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
