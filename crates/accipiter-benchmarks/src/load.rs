//! The load test (TST-2.10a): the release binary answers generated requests of generated users over
//! generated data, first in the lane `screen` alone, and then the same requests while many users
//! fill the lane `agents` and one user queues a hundred requests in `screen`.
//!
//! What it finds is what the rules forbid, never a time: a request of `screen` that waited for a
//! process of another lane, a user who waited more turns than LIM-5.3 allows, an error that is not
//! one the limits give, and a request without its records or its receipt. The percentiles of each
//! lane go in the report, and fail nothing.
//!
//! - [`publication`]: the data, the model and the publication, which the program reads.
//! - [`replica`]: the installed program, its configuration and its process.
//! - [`issuer`]: the issuer of the tokens of the users.
//! - [`exchange`]: one request over HTTP and its answer.
//! - [`traffic`]: the users and their requests.
//! - [`watch`]: what the status of the lanes says while the requests run.
//! - [`records`]: the records of the requests in the audit log, and their receipts.
//! - [`turns`]: the turns each user waited.
//! - [`report`]: the percentiles and the findings.

pub mod exchange;
pub mod issuer;
pub mod publication;
pub mod records;
pub mod replica;
pub mod report;
pub mod traffic;
pub mod turns;
pub mod watch;

use std::fmt;
use std::path::Path;

use issuer::LocalIssuer;
use replica::Replica;
use report::Report;
use traffic::{Phase, Traffic};

/// The load test could not be run: what failed. It is not a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError(String);

impl LoadError {
    /// The failure of `step`, for the reason `reason`.
    pub fn new(step: &str, reason: impl fmt::Display) -> Self {
        Self(format!("{step}: {reason}"))
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LoadError {}

/// Runs the load test in the empty directory `directory`: the program `program`, with its worker
/// program beside it, over a publication derived from the Mergus example `example` (TST-3.5).
///
/// # Errors
///
/// [`LoadError`] when a step before or after the load fails.
pub fn run(program: &Path, example: &Path, directory: &Path) -> Result<Report, LoadError> {
    let catalog = publication::publish(directory, example)?;
    let issuer = LocalIssuer::start()?;
    let replica = Replica::start(program, directory, &catalog, &issuer)?;
    replica.activate(&publication::model(), &issuer)?;
    let traffic = Traffic::new(&replica, &issuer);
    let alone = traffic.run(Phase::Alone)?;
    let loaded = traffic.run(Phase::Loaded)?;
    let records = records::read(&replica, &issuer)?;
    let receipts = records::trusted_receipts(&replica, &issuer, &[&alone, &loaded])?;
    let report = Report::new(&alone, &loaded, &records, &receipts);
    replica.stop()?;
    Ok(report)
}
