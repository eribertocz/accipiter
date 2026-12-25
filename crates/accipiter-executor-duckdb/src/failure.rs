//! The failures of the executor and their codes (ERR-1.1, EXD-4 to EXD-6).

use accipiter_contracts::codes::{ErrorCode, ExecutionCode, StartupCode};

use crate::messages::QueryFailure;

/// Why the executor did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorStartFailure {
    /// The engine of a process is not the expected version, or an extension embedded in the
    /// binary does not have its pinned SHA-256: Accipiter does not start
    /// (`ACC_EXD_ENGINE_VERSION`, EXD-2.2, EXD-2.4).
    EngineVersion,
    /// The engine could not be opened or prepared (EXD-3).
    Preparation,
    /// A worker process could not be launched (EXD-1.1).
    Launch,
    /// A temporary directory cannot be created, or does not belong only to Accipiter (EXD-3.5).
    TemporaryDirectoryNotPrivate,
}

impl ExecutorStartFailure {
    /// The start-up code of the registry, for the failures that have one.
    #[must_use]
    pub const fn startup_code(self) -> Option<StartupCode> {
        match self {
            Self::EngineVersion => Some(StartupCode::ExdEngineVersion),
            Self::Preparation | Self::Launch | Self::TemporaryDirectoryNotPrivate => None,
        }
    }
}

/// A runtime code of Menura raised by the SQL of a plan, such as `RDER-01` (Menura EXE-5.3):
/// `R`, upper-case letters, `-` and two digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeCode(String);

impl RuntimeCode {
    /// The runtime code at the start of `raised`, the message the SQL raised: the characters
    /// before its first `": "`, when they have the form of a runtime code (Menura EXE-5.3).
    #[must_use]
    pub fn of_raised_message(raised: &str) -> Option<Self> {
        let (code, _) = raised.split_once(": ")?;
        let (letters, digits) = code.split_once('-')?;
        let well_formed = letters.len() > 1
            && letters.starts_with('R')
            && letters.bytes().all(|byte| byte.is_ascii_uppercase())
            && digits.len() == 2
            && digits.bytes().all(|byte| byte.is_ascii_digit());
        well_formed.then(|| Self(code.to_owned()))
    }

    /// The code, as Menura writes it.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.0
    }
}

/// The original message of the engine. It is written only to the restricted technical log,
/// tied to the request (EXD-6.6, ERR-1.6); its `Debug` form shows none of it.
#[derive(Clone, PartialEq, Eq)]
pub struct EngineMessage(String);

impl EngineMessage {
    /// The message, for the restricted technical log only (ERR-1.6).
    #[must_use]
    pub fn restricted_detail(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for EngineMessage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("EngineMessage(..)")
    }
}

/// The code a failure is delivered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureCode {
    /// A code of Accipiter (ERR-1.10).
    Accipiter(ErrorCode),
    /// A `REXE` code of Menura raised by this executor (ERR-1.3).
    Execution(ExecutionCode),
    /// A runtime code of Menura raised by the SQL (EXD-6.5, ERR-1.3).
    Runtime(RuntimeCode),
}

/// Why a query gave no result. Batches delivered before the failure are not a result
/// (PRI-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionError {
    /// The worker process ended during the query (`ACC_EXD_WORKER_LOST`, EXD-1.5).
    WorkerLost,
    /// The `readable_until` of the publication has passed (`ACC_EXD_VERSION_EXPIRED`, EXD-4.7).
    VersionExpired,
    /// A source is not of the declared type (`ACC_EXD_SOURCE_ENGINE_MISMATCH`, EXD-4.10).
    SourceEngineMismatch,
    /// A table the request needs cannot be read by this version
    /// (`ACC_EXD_PIN_KIND_UNSUPPORTED`, EXD-2.4, EXD-4.5, EXD-4.9, EXD-4.12).
    PinKindUnsupported,
    /// The executor cannot guarantee that it reads exactly the versions of the plan
    /// (`REXE-04`, EXD-4.6): the request is not executed.
    VersionMismatch,
    /// A source is missing, does not answer, or lacks its key
    /// (`ACC_EXD_SOURCE_UNAVAILABLE`, EXD-6.7, EXD-4.13).
    SourceUnavailable,
    /// A parameter cannot be converted (`ACC_EXD_PARAMETER_TYPE`, EXD-5.3).
    ParameterType,
    /// The SQL is not a single read query (`ACC_EXD_NOT_A_QUERY`, EXD-5.7).
    NotAQuery,
    /// Memory and temporary disk are exhausted (`ACC_EXD_RESOURCES_EXCEEDED`, EXD-6.4).
    ResourcesExceeded,
    /// The result has more rows than the maximum (`REXE-01`, EXD-6.1).
    RowsExceeded,
    /// The query exceeded its time (`REXE-02`, EXD-6.2).
    TimeExceeded,
    /// The SQL raised a runtime code of Menura (EXD-6.5).
    Runtime(RuntimeCode),
    /// Any other error of the engine (`ACC_EXD_ENGINE_ERROR`, EXD-6.5, EXD-6.6).
    Engine(EngineMessage),
    /// The request was cancelled (EXD-6.3); the request path records it (REC-12.2).
    Cancelled,
    /// The result does not match the plan (REC-8.5); the request path records it.
    ResultSchemaMismatch,
}

impl ExecutionError {
    /// The code of the failure, or `None` for the failures the request path records itself
    /// (`Cancelled`, `ResultSchemaMismatch`).
    #[must_use]
    pub fn code(&self) -> Option<FailureCode> {
        let accipiter = |code| Some(FailureCode::Accipiter(code));
        match self {
            Self::WorkerLost => accipiter(ErrorCode::ExdWorkerLost),
            Self::VersionExpired => accipiter(ErrorCode::ExdVersionExpired),
            Self::SourceEngineMismatch => accipiter(ErrorCode::ExdSourceEngineMismatch),
            Self::PinKindUnsupported => accipiter(ErrorCode::ExdPinKindUnsupported),
            Self::SourceUnavailable => accipiter(ErrorCode::ExdSourceUnavailable),
            Self::ParameterType => accipiter(ErrorCode::ExdParameterType),
            Self::NotAQuery => accipiter(ErrorCode::ExdNotAQuery),
            Self::ResourcesExceeded => accipiter(ErrorCode::ExdResourcesExceeded),
            Self::Engine(_) => accipiter(ErrorCode::ExdEngineError),
            Self::RowsExceeded => Some(FailureCode::Execution(ExecutionCode::ResultRowsExceeded)),
            Self::TimeExceeded => Some(FailureCode::Execution(ExecutionCode::TimeLimitExceeded)),
            Self::VersionMismatch => {
                Some(FailureCode::Execution(ExecutionCode::PinnedVersionMismatch))
            }
            Self::Runtime(code) => Some(FailureCode::Runtime(code.clone())),
            Self::Cancelled | Self::ResultSchemaMismatch => None,
        }
    }

    /// The original message of the engine, for the restricted technical log only (EXD-6.6).
    #[must_use]
    pub const fn engine_message(&self) -> Option<&EngineMessage> {
        match self {
            Self::Engine(message) => Some(message),
            _ => None,
        }
    }
}

impl From<QueryFailure> for ExecutionError {
    fn from(failure: QueryFailure) -> Self {
        match failure {
            QueryFailure::ParameterType => Self::ParameterType,
            QueryFailure::NotAQuery => Self::NotAQuery,
            QueryFailure::SourceUnavailable(_) => Self::SourceUnavailable,
            QueryFailure::SourceEngineMismatch => Self::SourceEngineMismatch,
            QueryFailure::VersionExpired => Self::VersionExpired,
            QueryFailure::ResourcesExceeded { .. } => Self::ResourcesExceeded,
            QueryFailure::Interrupted => Self::Cancelled,
            QueryFailure::Runtime(code) => RuntimeCode::of_raised_message(&format!("{code}: "))
                .map_or_else(|| Self::Engine(EngineMessage(code)), Self::Runtime),
            QueryFailure::Engine(message) => Self::Engine(EngineMessage(message)),
        }
    }
}

/// A failure of a pool, which tells a source that was asked and cannot be read from any other
/// failure: only the first counts for its circuit breaker (LIM-9.1a, LIM-9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourcedFailure {
    /// `ACC_EXD_SOURCE_UNAVAILABLE` of a source that was asked, with its name when it is known.
    Asked(Option<String>),
    /// Any other failure, that of a source refused before it was asked included.
    Other(ExecutionError),
}

impl From<ExecutionError> for SourcedFailure {
    fn from(error: ExecutionError) -> Self {
        Self::Other(error)
    }
}

impl From<QueryFailure> for SourcedFailure {
    fn from(failure: QueryFailure) -> Self {
        match failure {
            QueryFailure::SourceUnavailable(source) => Self::Asked(source),
            failure => Self::Other(ExecutionError::from(failure)),
        }
    }
}

impl From<SourcedFailure> for ExecutionError {
    fn from(failure: SourcedFailure) -> Self {
        match failure {
            SourcedFailure::Asked(_) => Self::SourceUnavailable,
            SourcedFailure::Other(error) => error,
        }
    }
}

#[cfg(test)]
mod tests;
