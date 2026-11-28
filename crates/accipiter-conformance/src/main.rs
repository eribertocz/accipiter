//! The conformance suite runner (CFS-6): `accipiter-conformance [<id>]`, run from the repository
//! root. Without an argument it runs every case; with one, only the case with that `id`. It exits
//! with 0 if no case failed, 1 if one did, and 2 if the suite cannot run.

#![forbid(unsafe_code)]

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use accipiter_conformance::discover::case_files;
use accipiter_conformance::run::run_suite;
use accipiter_conformance::specification::{SetupError, Specification};
use accipiter_conformance::validate::Context;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (text, status) = match arguments.as_slice() {
        [] => run(None),
        [id] => run(Some(id)),
        _ => ("usage: accipiter-conformance [<id>]\n".to_owned(), 2),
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
fn run(id: Option<&String>) -> (String, u8) {
    match report(Path::new("."), id) {
        Ok(Some((text, failed))) => (text, u8::from(failed)),
        Ok(None) => (
            format!("no case has the id `{}`\n", id.map_or("", String::as_str)),
            2,
        ),
        Err(error) => (format!("{error}\n"), 2),
    }
}

fn report(root: &Path, id: Option<&String>) -> Result<Option<(String, bool)>, SetupError> {
    let specification = Specification::load(root)?;
    let fixtures = root.join("conformance").join("fixtures");
    let context = Context {
        specification: &specification,
        fixtures: &fixtures,
    };
    let report = run_suite(&case_files(root)?, context);
    let selected = match id {
        None => Some(report),
        Some(id) => report.only(id),
    };
    Ok(selected.map(|report| (report.text(), report.failed())))
}
