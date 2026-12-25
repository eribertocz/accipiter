//! Why an execution gave no result (REC-8.3, EXD-6.5, ERR-1.3).

use std::fmt;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};

/// The original message of the data store, for the technical log only (ERR-1.6). Its `Debug`
/// form shows none of it.
#[derive(Clone, PartialEq, Eq)]
pub struct EngineDetail(String);

impl EngineDetail {
    /// The message `text`.
    #[must_use]
    pub const fn new(text: String) -> Self {
        Self(text)
    }

    /// The message, for the technical log only (ERR-1.6).
    #[must_use]
    pub fn restricted_detail(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for EngineDetail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("EngineDetail(..)")
    }
}

/// Why an execution gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionFailure {
    /// A failure with a code of Accipiter. `ACC_EXD_SOURCE_UNAVAILABLE` here was decided from the
    /// publication and the configuration: no source was asked (LIM-9.4).
    Accipiter(ErrorCode),
    /// `ACC_EXD_SOURCE_UNAVAILABLE` of a source that was asked, for its circuit breaker alone: no
    /// answer names it (LIM-9.1a).
    SourceUnavailable {
        /// The name [`PublishedTable::data_source_of`](crate::PublishedTable::data_source_of)
        /// gives it; `None` when the engine does not tell which one failed.
        source: Option<String>,
    },
    /// A failure with the original message of the data store: `code`, with `detail` only for
    /// the technical log (ERR-1.6).
    Engine {
        /// The code delivered.
        code: ErrorCode,
        /// The original message.
        detail: EngineDetail,
    },
    /// `REXE-01` or `REXE-02` (REC-8.3), or another `REXE` code of the executor (ERR-1.3).
    Execution(ExecutionCode),
    /// Another Menura code raised while the query ran, such as `RDER-01` (EXD-6.5).
    Runtime(String),
    /// The execution was cancelled (REC-12.1).
    Cancelled,
    /// The result does not match the plan (REC-8.5).
    ResultSchemaMismatch,
}
