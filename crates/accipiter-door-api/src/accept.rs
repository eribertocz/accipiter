//! The media type of each form in which a result is delivered, which the `Accept` check of API-3.3
//! looks for.

use accipiter_contracts::common::ResultFormat;
use accipiter_core::{Collected, ExportFormat};

/// The media type of an Arrow IPC stream (API-3.3).
pub(crate) const ARROW_STREAM: &str = "application/vnd.apache.arrow.stream";

/// The media type of an `accipiter.result` document (API-3.3).
pub(crate) const JSON: &str = "application/json";

/// The media type of an exported Parquet file (JOB-5.2).
const PARQUET_FILE: &str = "application/vnd.apache.parquet";

/// The media type of an exported Arrow file (JOB-5.2).
const ARROW_FILE: &str = "application/vnd.apache.arrow.file";

/// The media type of `format`.
pub(crate) const fn media_type(format: ResultFormat) -> &'static str {
    match format {
        ResultFormat::Arrow => ARROW_STREAM,
        ResultFormat::Json => JSON,
    }
}

/// The media type of what is `collected`.
pub(crate) const fn collected_media_type(collected: Collected) -> &'static str {
    match collected {
        Collected::Result(format) | Collected::Page { format, .. } => media_type(format),
        Collected::File(ExportFormat::Parquet) => PARQUET_FILE,
        Collected::File(ExportFormat::Arrow) => ARROW_FILE,
    }
}
