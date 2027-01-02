//! The measurements, by the clock of this machine: `cargo run --release -p accipiter-benchmarks`.
//! The figures depend on the machine and its load: they compare two ways on one machine, and
//! gate nothing.
//!
//! With `fingerprint` it measures only the fingerprint of a result (RCP-3.3b), in a minute or less.
//!
//! With `load <program> <example> <directory>` it runs the load test instead (TST-2.10a): the
//! release program `accipiter`, with `accipiter-worker` beside it, over a publication derived from
//! the Mergus manifest `example`, in `directory`, which must not exist. It writes
//! `<directory>/report.json` and ends with failure when it finds something that the rules forbid.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use accipiter_benchmarks::catalog::{FirstPage, Found};
use accipiter_benchmarks::compilation::{SIMULTANEOUS, Workload};
use accipiter_benchmarks::fingerprints::GeneratedResult;
use accipiter_benchmarks::load::{self, LoadError};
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
/// The rows of each result whose fingerprint is measured.
const FINGERPRINT_ROWS: u32 = 1_000_000;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let passed = match arguments[..] {
        [] => measure().is_some(),
        ["fingerprint"] => written(fingerprints()).is_some(),
        ["load", program, example, directory] => {
            loaded(Path::new(program), Path::new(example), Path::new(directory))
        }
        _ => written(Some(
            "usage: accipiter-benchmarks [fingerprint | load <program> <example> <directory>]\n"
                .to_owned(),
        ))
        .is_none(),
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs the load test and writes its report; whether it found nothing.
fn loaded(program: &Path, example: &Path, directory: &Path) -> bool {
    let run = || {
        std::fs::create_dir_all(directory.parent().unwrap_or(directory))
            .and_then(|()| std::fs::create_dir(directory))
            .and_then(|()| directory.canonicalize())
            .map_err(|error| LoadError::new("create the directory", error))
            .and_then(|directory| {
                let report = load::run(program, example, &directory)?;
                std::fs::write(directory.join("report.json"), report.json().to_string())
                    .map_err(|error| LoadError::new("write the report", error))?;
                Ok(report)
            })
    };
    match run() {
        Ok(report) => written(Some(report.text())).is_some() && report.findings.is_empty(),
        Err(error) => written(Some(format!("FAIL {error}\n"))).is_none(),
    }
}

/// The measurements; `None` when one of them fails.
fn measure() -> Option<()> {
    // Each table is written once it is measured: the compilations take minutes.
    let workload = Workload::of(&Shape::TARGET)?;
    written(search_report(&workload))?;
    written(first_page(&workload))?;
    written(results())?;
    written(fingerprints())?;
    written(report(&workload).ok())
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

/// The table of the cost of the fingerprint for each row, in microseconds.
fn fingerprints() -> Option<String> {
    let clock = SystemClock::new();
    let mut text =
        format!("fingerprint over {FINGERPRINT_ROWS} rows, one core (microseconds for each row)\n");
    for width in [1, 10, 50] {
        let result = GeneratedResult::of(width)?;
        let time = result.time_for_each_row(&clock, FINGERPRINT_ROWS)?;
        // Writing to a string never fails.
        let _ = writeln!(
            text,
            "{width} columns: {:.2}",
            time.as_secs_f64() * 1_000_000.0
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
