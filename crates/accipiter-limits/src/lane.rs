//! The limits of a lane and the limits of one execution in it (LIM-1.1, LIM-1.2, LIM-6).

use std::num::NonZeroU64;
use std::time::Duration;

use accipiter_ports::{ByteSize, ExecutionLimits, PlanLimits};

/// The limits of a lane. In 0.3.0 the one lane has the general limits, `[limits.defaults]`,
/// which declare every one of them (LIM-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneLimits {
    /// The time limit of an execution.
    pub timeout: Duration,
    /// The maximum of rows of a result.
    pub max_rows: u64,
    /// The maximum of bytes of a result (LIM-6.2).
    pub max_result_bytes: ByteSize,
    /// The requests a user may make per minute (LIM-4.2).
    pub requests_per_minute: NonZeroU64,
    /// The requests a user may have queued or executing at once (LIM-4.3).
    pub concurrent_requests: NonZeroU64,
    /// The memory cap of each worker process of the lane (LIM-6.3).
    pub worker_memory: ByteSize,
    /// The temporary disk of each worker process of the lane (LIM-6.3).
    pub worker_temp: ByteSize,
}

impl LaneLimits {
    /// The limits of an execution in the lane of a plan that declares `plan`: for time and
    /// rows, the lower of the plan's and the lane's (LIM-6.1); the rest, the lane's (LIM-6.2,
    /// LIM-6.3). The strictest always holds, so no plan can raise a limit (LIM-1.2).
    #[must_use]
    pub fn execution_limits(&self, plan: PlanLimits) -> ExecutionLimits {
        let timeout = plan
            .timeout
            .map_or(self.timeout, |timeout| timeout.min(self.timeout));
        let max_rows = plan
            .max_rows
            .map_or(self.max_rows, |rows| rows.min(self.max_rows));
        ExecutionLimits::new(
            timeout,
            max_rows,
            self.max_result_bytes,
            self.worker_memory,
            self.worker_temp,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane() -> LaneLimits {
        LaneLimits {
            timeout: Duration::from_secs(30),
            max_rows: 1_000_000,
            max_result_bytes: ByteSize::new(512 << 20),
            requests_per_minute: NonZeroU64::MIN.saturating_add(119),
            concurrent_requests: NonZeroU64::MIN.saturating_add(7),
            worker_memory: ByteSize::new(4 << 30),
            worker_temp: ByteSize::new(8 << 30),
        }
    }

    #[test]
    fn lim_1_1_every_execution_has_all_four_limits() {
        let limits = lane().execution_limits(PlanLimits::default());
        assert_eq!(limits.timeout(), Duration::from_secs(30));
        assert_eq!(limits.max_rows(), 1_000_000);
        assert_eq!(limits.max_result_bytes(), ByteSize::new(512 << 20));
        assert_eq!(limits.worker_memory(), ByteSize::new(4 << 30));
    }

    #[test]
    fn lim_1_2_a_plan_cannot_raise_a_limit_of_the_lane() {
        let plan = PlanLimits {
            timeout: Some(Duration::from_secs(3_600)),
            max_rows: Some(u64::MAX),
        };
        let limits = lane().execution_limits(plan);
        assert_eq!(limits.timeout(), Duration::from_secs(30));
        assert_eq!(limits.max_rows(), 1_000_000);
    }

    #[test]
    fn lim_6_1_time_and_rows_are_the_lower_of_plan_and_lane() {
        let plan = PlanLimits {
            timeout: Some(Duration::from_secs(5)),
            max_rows: Some(10),
        };
        let limits = lane().execution_limits(plan);
        assert_eq!(limits.timeout(), Duration::from_secs(5));
        assert_eq!(limits.max_rows(), 10);
        let mixed = PlanLimits {
            timeout: Some(Duration::from_secs(60)),
            max_rows: Some(10),
        };
        let limits = lane().execution_limits(mixed);
        assert_eq!(limits.timeout(), Duration::from_secs(30));
        assert_eq!(limits.max_rows(), 10);
    }

    #[test]
    fn lim_6_2_the_maximum_of_result_bytes_is_the_lane_s() {
        let limits = lane().execution_limits(PlanLimits::default());
        let mut count = limits.result_byte_count();
        assert_eq!(count.count_batch(512 << 20), Ok(()));
        assert_eq!(
            count.count_batch(1),
            Err(accipiter_ports::LimitRejection::ResultBytes)
        );
    }

    #[test]
    fn lim_6_3_memory_and_temporary_disk_are_the_worker_s_of_the_lane() {
        let plan = PlanLimits {
            timeout: Some(Duration::from_secs(1)),
            max_rows: Some(1),
        };
        let limits = lane().execution_limits(plan);
        assert_eq!(limits.worker_memory(), ByteSize::new(4 << 30));
        assert_eq!(limits.worker_temp(), ByteSize::new(8 << 30));
    }
}
