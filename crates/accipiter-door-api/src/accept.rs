//! The media type of each result format, which the `Accept` check of API-3.3 looks for.

use accipiter_contracts::common::ResultFormat;

/// The media type of an Arrow IPC stream (API-3.3).
pub(crate) const ARROW_STREAM: &str = "application/vnd.apache.arrow.stream";

/// The media type of an `accipiter.result` document (API-3.3).
pub(crate) const JSON: &str = "application/json";

/// The media type of `format`.
pub(crate) const fn media_type(format: ResultFormat) -> &'static str {
    match format {
        ResultFormat::Arrow => ARROW_STREAM,
        ResultFormat::Json => JSON,
    }
}
