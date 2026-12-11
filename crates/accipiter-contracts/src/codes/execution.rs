//! The Menura codes of ERR-1.3: the `REXE` codes that Accipiter's own executor raises, and the
//! class and message of the other Menura codes.

use crate::documents::error::ErrorClass;

/// A Menura `REXE` code raised by Accipiter's own executor (ERR-1.3), with the fixed message and
/// the class of the ERR-1.3 table. Its document has `source = "menura"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ExecutionCode {
    /// `REXE-01`: the result has more rows than the maximum.
    ResultRowsExceeded,
    /// `REXE-02`: the query exceeded its time limit.
    TimeLimitExceeded,
    /// `REXE-03`: the time-zone data of the data store does not match the plan.
    TimeZoneDataMismatch,
    /// `REXE-04`: a table does not match its pinned version.
    PinnedVersionMismatch,
}

impl ExecutionCode {
    /// Every code, in the order of the ERR-1.3 table.
    pub const ALL: &'static [Self] = &[
        Self::ResultRowsExceeded,
        Self::TimeLimitExceeded,
        Self::TimeZoneDataMismatch,
        Self::PinnedVersionMismatch,
    ];

    /// The original Menura text of the code (ERR-1.3).
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::ResultRowsExceeded => "REXE-01",
            Self::TimeLimitExceeded => "REXE-02",
            Self::TimeZoneDataMismatch => "REXE-03",
            Self::PinnedVersionMismatch => "REXE-04",
        }
    }

    /// The class of the code (ERR-1.3).
    #[must_use]
    pub const fn class(self) -> ErrorClass {
        match self {
            Self::ResultRowsExceeded => ErrorClass::ResultLimit,
            Self::TimeLimitExceeded => ErrorClass::Timeout,
            Self::TimeZoneDataMismatch | Self::PinnedVersionMismatch => ErrorClass::Unavailable,
        }
    }

    /// The fixed English message of the code (ERR-1.3).
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::ResultRowsExceeded => "The result has more rows than the maximum.",
            Self::TimeLimitExceeded => "The query exceeded its time limit.",
            Self::TimeZoneDataMismatch => {
                "The time-zone data of the data store does not match the plan."
            }
            Self::PinnedVersionMismatch => "A table does not match its pinned version.",
        }
    }
}

/// The class of every Menura compilation code (REC-6.4, ERR-1.3): its document has
/// `source = "menura"` and the message of its Menura diagnostic.
pub const COMPILATION_CLASS: ErrorClass = ErrorClass::InvalidQuery;

/// The class of every Menura code raised while the query runs, other than `REXE-01` to
/// `REXE-04` (EXD-6.5, ERR-1.3, decision 0083): its document has `source = "menura"` and
/// [`RUNTIME_MESSAGE`].
pub const RUNTIME_CLASS: ErrorClass = ErrorClass::InvalidQuery;

/// The fixed message of every Menura code raised while the query runs, other than `REXE-01` to
/// `REXE-04` (ERR-1.3, decision 0083).
pub const RUNTIME_MESSAGE: &str = "The query failed while it ran in the data store.";
