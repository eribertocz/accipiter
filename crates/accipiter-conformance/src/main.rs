//! The conformance suite runner (CFS-6): `accipiter-conformance [--reversed] [<id>]`, run from the
//! repository root. Without an `id` it runs every case; with one, only the case with that `id`.
//! `--reversed` runs the cases in the opposite order, which changes no result (CFS-3.10). It exits
//! with 0 if no case failed, 1 if one did, and 2 if the suite cannot run.

#![forbid(unsafe_code)]

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use accipiter_conformance::discover::{case_files, files_of};
use accipiter_conformance::live::executor::LiveExecutor;
use accipiter_conformance::run::run_suite;
use accipiter_conformance::specification::Specification;
use accipiter_conformance::validate::Context;

/// The option that runs the cases in the opposite order.
const REVERSED: &str = "--reversed";

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let is_reversed = arguments.first().is_some_and(|first| first == REVERSED);
    if is_reversed {
        arguments.remove(0);
    }
    let (text, status) = match arguments.as_slice() {
        [] => run(None, is_reversed),
        [id] if !id.starts_with('-') => run(Some(id), is_reversed),
        _ => {
            let usage = "usage: accipiter-conformance [--reversed] [<id>]\n";
            (usage.to_owned(), 2)
        }
    };
    let mut output = std::io::stdout().lock();
    match output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
    {
        Ok(()) => ExitCode::from(status),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Run the suite, or one case of it, from the current directory.
fn run(id: Option<&str>, is_reversed: bool) -> (String, u8) {
    match report(Path::new("."), id, is_reversed) {
        Ok(Some((text, failed))) => (text, u8::from(failed)),
        Ok(None) => (format!("no case has the id `{}`\n", id.unwrap_or("")), 2),
        Err(error) => (format!("{error}\n"), 2),
    }
}

/// The report and whether a case failed; `None` when no case has the `id`.
fn report(
    root: &Path,
    id: Option<&str>,
    is_reversed: bool,
) -> Result<Option<(String, bool)>, Box<dyn std::error::Error>> {
    let specification = Specification::load(root)?;
    let conformance = root.join("conformance");
    let context = Context {
        specification: &specification,
        fixtures: &conformance.join("fixtures"),
        golden: &conformance.join("golden"),
    };
    let mut files = case_files(root)?;
    if let Some(id) = id {
        files = files_of(id, files);
        if files.is_empty() {
            return Ok(None);
        }
    }
    if is_reversed {
        files.reverse();
    }
    let report = run_suite(&files, context, &LiveExecutor::of(root)?);
    Ok(Some((report.text(), report.failed())))
}
