//! The lines `serve` writes: one JSON object each, on standard output for the life of the process
//! and on standard error for its warnings and the restricted technical log (ADM-10.4).
//!
//! Every line has at least `timestamp`, `level` and `message`. No line holds what OPS-5.2
//! forbids: a message is a fixed text, a line of a report or a code.

use std::io::Write;
use std::sync::Arc;

use accipiter_core::Clock;
use serde_json::Value;

use crate::telemetry::time::rfc3339;

/// The message once the replica serves (ADM-10.4).
pub const STARTED: &str = "started";
/// The message once a stop signal arrived (ADM-10.4).
pub const STOPPING: &str = "stopping";
/// The message once the replica stopped (ADM-10.4).
pub const STOPPED: &str = "stopped";

/// The message of a thread that panicked. The payload of the panic is never written: it could
/// hold a value.
const THREAD_FAILED: &str = "ACC_INTERNAL: a thread failed";

/// The level of a line (ADM-10.4). `serve` writes no line of the levels `debug` and `trace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineLevel {
    /// A failure.
    Error,
    /// A warning.
    Warn,
    /// The life of the process.
    Info,
}

impl LineLevel {
    /// The level as the line writes it.
    const fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }
}

/// `text` as a JSON string.
pub fn quoted(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

/// The three members of every line, without braces, for a line written at `unix_nanoseconds`.
pub fn common_members(unix_nanoseconds: i128, level: LineLevel, message: &str) -> String {
    format!(
        "\"timestamp\":{},\"level\":{},\"message\":{}",
        quoted(&rfc3339(unix_nanoseconds)),
        quoted(level.name()),
        quoted(message),
    )
}

/// Writes the lines of `serve`, with the time of the injected clock (ENG-4.2).
#[derive(Clone)]
pub struct ProcessLog {
    clock: Arc<dyn Clock>,
}

impl ProcessLog {
    /// The lines of a process whose clock is `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }

    /// The line of `message`.
    fn line(&self, level: LineLevel, message: &str) -> String {
        let now = self.clock.now_utc().unix_nanoseconds();
        format!("{{{}}}\n", common_members(now, level, message))
    }

    /// One `error` line per line of `report`, the report of a start-up failure.
    pub fn report(&self, report: &str) -> String {
        report
            .lines()
            .map(|line| self.line(LineLevel::Error, line))
            .collect()
    }

    /// Writes `message` on standard output, as a step of the life of the process.
    pub fn life(&self, message: &str) {
        write(
            &mut std::io::stdout().lock(),
            &self.line(LineLevel::Info, message),
        );
    }

    /// Writes `message` on standard error.
    pub fn error_stream(&self, level: LineLevel, message: &str) {
        write(&mut std::io::stderr().lock(), &self.line(level, message));
    }

    /// From now on, a thread that panics writes one line with the place in the code, in place of
    /// the text of the standard library.
    pub fn take_panics(&self) {
        let log = self.clone();
        std::panic::set_hook(Box::new(move |panic| {
            let place = panic.location().map_or_else(String::new, |location| {
                format!(" at {}:{}", location.file(), location.line())
            });
            log.error_stream(LineLevel::Error, &format!("{THREAD_FAILED}{place}"));
        }));
    }
}

/// Writes `line` whole to `output`. A failed write is not reported: there is nowhere to.
fn write(output: &mut dyn Write, line: &str) {
    let _ = output
        .write_all(line.as_bytes())
        .and_then(|()| output.flush());
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_core::SystemClock;

    #[test]
    fn adm_10_4_the_line_has_its_time_its_level_and_its_message() {
        assert_eq!(
            common_members(1, LineLevel::Warn, "a \"b\"\n"),
            r#""timestamp":"1970-01-01T00:00:00.000000001Z","level":"warn","message":"a \"b\"\n""#
        );
    }

    #[test]
    fn adm_10_4_a_report_is_one_error_line_per_line() {
        let log = ProcessLog::new(Arc::new(SystemClock::new()));
        let text = log.report("first: a\nsecond\n");
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let messages: Vec<&str> = lines
            .iter()
            .map(|line| line["message"].as_str().unwrap())
            .collect();
        assert_eq!(messages, ["first: a", "second"]);
        assert!(lines.iter().all(|line| line["level"] == "error"));
    }
}
