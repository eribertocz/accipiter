//! A request or an execution refused by a limit (LIM-1.3).

use accipiter_contracts::codes::ErrorCode;

/// `retry_after_seconds` of a rejection for simultaneous requests: the instant a slot frees
/// cannot be known in advance (LIM-4.3).
pub const CONCURRENCY_RETRY_AFTER_SECONDS: u64 = 1;

/// The limit that refused, named by its code (LIM-1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LimitRejection {
    /// `ACC_LIM_RATE`: the requests per minute of the user in the lane (LIM-4.2).
    Rate {
        /// Whole seconds, rounded up, until the oldest counted request leaves the window.
        retry_after_seconds: u64,
    },
    /// `ACC_LIM_CONCURRENCY`: the simultaneous requests of the user in the lane (LIM-4.3).
    Concurrency,
    /// `ACC_LIM_QUOTA`: the daily quota of the user in the lane (LIM-4.4).
    Quota {
        /// Whole seconds, rounded up, until the quota resets.
        retry_after_seconds: u64,
    },
    /// `ACC_LIM_RESULT_BYTES`: the result bytes of the lane; the execution is cancelled
    /// (LIM-6.2).
    ResultBytes,
    /// `ACC_LIM_QUEUE_FULL`: the length of the queue of the lane (LIM-5.1).
    QueueFull {
        /// The maximum wait in the queue, never above 60 seconds (LIM-5.2).
        retry_after_seconds: u64,
    },
    /// `ACC_LIM_QUEUE_TIMEOUT`: the maximum wait in the queue of the lane (LIM-5.2).
    QueueTimeout {
        /// That maximum, never above 60 seconds.
        retry_after_seconds: u64,
    },
    /// `ACC_LIM_SOURCE_CIRCUIT_OPEN`: the circuit breaker of a source of the query (LIM-9.2).
    SourceCircuitOpen {
        /// The seconds until its next probe, rounded up and never below 1.
        retry_after_seconds: u64,
    },
}

impl LimitRejection {
    /// The code that names the limit (LIM-1.3).
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        match self {
            Self::Rate { .. } => ErrorCode::LimRate,
            Self::Concurrency => ErrorCode::LimConcurrency,
            Self::Quota { .. } => ErrorCode::LimQuota,
            Self::ResultBytes => ErrorCode::LimResultBytes,
            Self::QueueFull { .. } => ErrorCode::LimQueueFull,
            Self::QueueTimeout { .. } => ErrorCode::LimQueueTimeout,
            Self::SourceCircuitOpen { .. } => ErrorCode::LimSourceCircuitOpen,
        }
    }

    /// When to retry, in whole seconds (LIM-1.3, ERR-2.4): present for the codes of the classes
    /// `rate_limited` and `unavailable`, absent for the result bytes, whose class is `result_limit`.
    #[must_use]
    pub const fn retry_after_seconds(self) -> Option<u64> {
        match self {
            Self::Rate {
                retry_after_seconds,
            }
            | Self::Quota {
                retry_after_seconds,
            }
            | Self::QueueFull {
                retry_after_seconds,
            }
            | Self::QueueTimeout {
                retry_after_seconds,
            }
            | Self::SourceCircuitOpen {
                retry_after_seconds,
            } => Some(retry_after_seconds),
            Self::Concurrency => Some(CONCURRENCY_RETRY_AFTER_SECONDS),
            Self::ResultBytes => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lim_1_3_a_rejection_names_its_limit_and_when_to_retry() {
        let rate = LimitRejection::Rate {
            retry_after_seconds: 17,
        };
        assert_eq!(rate.code().text(), "ACC_LIM_RATE");
        assert_eq!(rate.retry_after_seconds(), Some(17));
        let concurrency = LimitRejection::Concurrency;
        assert_eq!(concurrency.code().text(), "ACC_LIM_CONCURRENCY");
        assert_eq!(concurrency.retry_after_seconds(), Some(1));
        let bytes = LimitRejection::ResultBytes;
        assert_eq!(bytes.code().text(), "ACC_LIM_RESULT_BYTES");
        assert_eq!(bytes.retry_after_seconds(), None);
    }

    #[test]
    fn lim_1_3_retry_after_is_present_exactly_where_err_2_4_requires_it() {
        let all = [
            LimitRejection::Rate {
                retry_after_seconds: 1,
            },
            LimitRejection::Concurrency,
            LimitRejection::Quota {
                retry_after_seconds: 3_600,
            },
            LimitRejection::ResultBytes,
            LimitRejection::QueueFull {
                retry_after_seconds: 10,
            },
            LimitRejection::QueueTimeout {
                retry_after_seconds: 10,
            },
            LimitRejection::SourceCircuitOpen {
                retry_after_seconds: 1,
            },
        ];
        for rejection in all {
            assert_eq!(
                rejection.retry_after_seconds().is_some(),
                rejection.code().requires_retry_after()
            );
        }
    }
}
