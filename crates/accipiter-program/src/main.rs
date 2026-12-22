//! Configuration, start-up and command line (binary `accipiter`).
//!
//! Accipiter has no screens: the command line is its only local interface (ADM-1.6). Every line
//! the command line prints goes to standard output.

#![forbid(unsafe_code)]

mod admin;
mod command_line;
mod configuration;
mod connect;
mod events;
mod explain;
mod probe;
mod process_log;
mod receipt_verify;
mod serve;
mod telemetry;

use std::io::Write as _;
use std::process::ExitCode;

use accipiter_core::{Clock as _, SystemClock};
use command_line::{Command, UsageError};

/// The line that follows a usage error (ADM-2.13).
const COMMANDS: &str = "commands: serve, check, identity explain, audit verify, receipt verify, \
                        admin, probe, backup verify, --version";

/// What a command prints on standard output and the status it exits with.
struct Outcome {
    text: String,
    status: u8,
}

impl Outcome {
    /// The outcome that prints `text` and exits with `status`.
    const fn new(text: String, status: u8) -> Self {
        Self { text, status }
    }
}

fn main() -> ExitCode {
    let outcome = run(std::env::args_os().skip(1));
    let mut output = std::io::stdout().lock();
    let written = output
        .write_all(outcome.text.as_bytes())
        .and_then(|()| output.flush());
    match written {
        Ok(()) => ExitCode::from(outcome.status),
        Err(_) => ExitCode::FAILURE,
    }
}

/// Run the command the arguments name. `check` only reads the files given and, when a key is
/// revoked in the configuration, the receipt signing key it compares with (RCP-4.6b): no
/// network, no file written (ADM-1.5, ADM-2.4); `check --connect` also reads each target it
/// checks, and writes nothing (ADM-2.4a); `audit verify` reads the places and writes nothing
/// (AUD-8.4a), and `backup verify` a copy of them (ADM-10.9); `receipt verify` reads its local
/// files only (RCP-6.3a).
fn run(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> Outcome {
    let clock = SystemClock::new();
    let started = clock.now_monotonic();
    match command_line::parse(arguments) {
        Ok(Command::Check(files)) => {
            let report = configuration::check(&files, &configuration::reference_schema().schema);
            let status = u8::from(!report.is_valid());
            Outcome {
                text: report.text(),
                status,
            }
        }
        Ok(Command::CheckConnect(files)) => connect::run(&files),
        Ok(Command::Admin(command)) => admin::run(&command),
        Ok(Command::Serve(files)) => serve::run(&files),
        Ok(Command::Explain { files, token_file }) => explain::run(&files, &token_file),
        Ok(Command::AuditVerify {
            config,
            keys,
            range,
        }) => {
            let verified = serve::verify::run(&config, &keys, &range);
            answer(verified, UsageError::AuditVerify)
        }
        Ok(Command::Version) => {
            Outcome::new(format!("accipiter {}\n", env!("CARGO_PKG_VERSION")), 0)
        }
        Ok(Command::Probe(files)) => {
            Outcome::new(String::new(), probe::run(&clock, started, &files))
        }
        Ok(Command::BackupVerify {
            config,
            source,
            keys,
        }) => {
            let verified = serve::backup::run(&config, &source, keys.as_deref());
            answer(verified, UsageError::BackupVerify)
        }
        Ok(Command::ReceiptVerify(files)) => {
            let printed = receipt_verify::run(&files);
            Outcome::new(printed.text, printed.status)
        }
        Err(error) => usage(error),
    }
}

/// The outcome of a verification; a key set that is not one is a usage error of `command`.
fn answer(verified: serve::verify::Verified, command: UsageError) -> Outcome {
    match verified {
        serve::verify::Verified::Printed(text, status) => Outcome::new(text, status),
        serve::verify::Verified::KeysInvalid => usage(command),
    }
}

/// The lines of a usage error; the argument that was not understood is never repeated.
fn usage(error: UsageError) -> Outcome {
    Outcome {
        text: format!("ACC_ADM_USAGE_INVALID: {}\n{COMMANDS}\n", error.command()),
        status: 2,
    }
}
