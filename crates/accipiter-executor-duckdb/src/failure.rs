//! The failures of the executor and their codes (ERR-1.1).

use accipiter_contracts::codes::{ErrorCode, StartupCode};

use crate::messages::QueryFailure;
use crate::process::RunFailure;

/// Why the executor did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorStartFailure {
    /// The engine of a process is not the expected version: Accipiter does not start
    /// (`ACC_EXD_ENGINE_VERSION`, EXD-2.2).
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

/// Why a query gave no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionError {
    /// The worker process ended during the query (`ACC_EXD_WORKER_LOST`, EXD-1.5).
    WorkerLost,
    /// The query has parameters, which this version does not bind yet (EXD-5.1).
    ParametersNotYetBound,
    /// The engine failed.
    Engine,
}

impl ExecutionError {
    /// The code the client receives.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::WorkerLost => ErrorCode::ExdWorkerLost,
            Self::ParametersNotYetBound => ErrorCode::NotYetAvailable,
            Self::Engine => ErrorCode::Internal,
        }
    }
}

impl From<RunFailure> for ExecutionError {
    fn from(failure: RunFailure) -> Self {
        match failure {
            RunFailure::Lost => Self::WorkerLost,
            RunFailure::Query(failure) => Self::from(failure),
        }
    }
}

impl From<QueryFailure> for ExecutionError {
    fn from(failure: QueryFailure) -> Self {
        match failure {
            QueryFailure::ParametersNotYetBound => Self::ParametersNotYetBound,
            QueryFailure::Engine => Self::Engine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_1_5_a_lost_worker_is_acc_exd_worker_lost() {
        assert_eq!(
            ExecutionError::from(RunFailure::Lost).code().text(),
            "ACC_EXD_WORKER_LOST"
        );
    }

    #[test]
    fn exd_2_2_another_engine_version_stops_the_start() {
        assert_eq!(
            ExecutorStartFailure::EngineVersion
                .startup_code()
                .map(StartupCode::text),
            Some("ACC_EXD_ENGINE_VERSION")
        );
    }
}
