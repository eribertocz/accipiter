//! The restricted technical log: the internal detail of an error, apart from the general
//! stream (OPS-5.3, ERR-1.6).
//!
//! It is written to standard error, one JSON object per line with exactly the members
//! `time`, `request_id`, `code` and `detail`, in that order, then those of every line of `serve`:
//! `timestamp`, equal to `time`, `level`, `error`, and `message`, equal to `code` (ADM-10.4).
//! `time` is an RFC 3339 date-time in
//! UTC read from the injected clock (ENG-4.2). An entry is a `tracing` event of the target
//! [`RESTRICTED_TARGET`](accipiter_contracts::telemetry::RESTRICTED_TARGET); it is never exported through OTLP. The lines of IDN-11.9 are not
//! written here.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use super::fields::Fields;
use super::time::rfc3339;
use crate::process_log::{LineLevel, common_members, quoted};
use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{Clock, RequestId};

/// One entry: the request, the code of the registry, and the internal detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestrictedEntry {
    /// The request the error belongs to.
    pub request_id: RequestId,
    /// The code of the error.
    pub code: ErrorCode,
    /// The internal detail of the error (ERR-1.6).
    pub detail: String,
}

impl RestrictedEntry {
    /// The entry `fields` describe, or `None` when the request identifier, the code of the
    /// registry or the detail is missing or malformed.
    pub fn of(fields: &Fields) -> Option<Self> {
        Some(Self {
            request_id: RequestId::parse(fields.text("request_id")?).ok()?,
            code: ErrorCode::from_text(fields.text("code")?)?,
            detail: fields.text("detail")?.to_owned(),
        })
    }
}

/// Writes the entries of the restricted technical log, one line each.
pub struct RestrictedLog {
    clock: Arc<dyn Clock>,
    output: Mutex<Box<dyn Write + Send>>,
}

impl std::fmt::Debug for RestrictedLog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RestrictedLog")
            .finish_non_exhaustive()
    }
}

/// The line of `entry` written at `unix_nanoseconds`.
pub fn line(entry: &RestrictedEntry, unix_nanoseconds: i128) -> String {
    format!(
        "{{\"time\":{},\"request_id\":{},\"code\":{},\"detail\":{},{}}}\n",
        quoted(&rfc3339(unix_nanoseconds)),
        quoted(&entry.request_id.to_string()),
        quoted(entry.code.text()),
        quoted(&entry.detail),
        common_members(unix_nanoseconds, LineLevel::Error, entry.code.text()),
    )
}

impl RestrictedLog {
    /// A log that writes to `output`, with the time of `clock`.
    pub fn new(clock: Arc<dyn Clock>, output: Box<dyn Write + Send>) -> Self {
        Self {
            clock,
            output: Mutex::new(output),
        }
    }

    /// Writes `entry`. A failed write is not reported: the log never fails a request.
    pub fn write(&self, entry: &RestrictedEntry) {
        let text = line(entry, self.clock.now_utc().unix_nanoseconds());
        let mut output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = output
            .write_all(text.as_bytes())
            .and_then(|()| output.flush());
    }
}
