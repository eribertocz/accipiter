//! The limits of one execution and the count of its result bytes (LIM-1.1, LIM-6).

use std::time::Duration;

use super::LimitRejection;

/// A number of bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteSize(u64);

impl ByteSize {
    /// `bytes` bytes.
    #[must_use]
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// The number of bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.0
    }
}

/// The limits a plan declares for its execution (LIM-6.1, REC-8.2). A limit the plan does not
/// declare leaves the lane's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanLimits {
    /// The time limit of the plan.
    pub timeout: Option<Duration>,
    /// The maximum of rows of the plan.
    pub max_rows: Option<u64>,
}

/// The limits of one execution: every execution has all of them (LIM-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionLimits {
    timeout: Duration,
    max_rows: u64,
    max_result_bytes: ByteSize,
    worker_memory: ByteSize,
    worker_temp: ByteSize,
}

impl ExecutionLimits {
    /// The limits of an execution, as the limits component decides them.
    #[must_use]
    pub const fn new(
        timeout: Duration,
        max_rows: u64,
        max_result_bytes: ByteSize,
        worker_memory: ByteSize,
        worker_temp: ByteSize,
    ) -> Self {
        Self {
            timeout,
            max_rows,
            max_result_bytes,
            worker_memory,
            worker_temp,
        }
    }

    /// The time limit; exceeding it is `REXE-02` (LIM-6.1).
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The maximum of rows; exceeding it is `REXE-01` (LIM-6.1).
    #[must_use]
    pub const fn max_rows(&self) -> u64 {
        self.max_rows
    }

    /// The maximum of result bytes (LIM-6.2).
    #[must_use]
    pub const fn max_result_bytes(&self) -> ByteSize {
        self.max_result_bytes
    }

    /// The memory cap of the worker process of the lane (LIM-6.3).
    #[must_use]
    pub const fn worker_memory(&self) -> ByteSize {
        self.worker_memory
    }

    /// The temporary disk of the worker process of the lane (LIM-6.3).
    #[must_use]
    pub const fn worker_temp(&self) -> ByteSize {
        self.worker_temp
    }

    /// A count of result bytes against the maximum of these limits (LIM-6.2).
    #[must_use]
    pub const fn result_byte_count(&self) -> ResultByteCount {
        ResultByteCount::new(self.max_result_bytes)
    }
}

/// The count of the result bytes of one execution (LIM-6.2).
///
/// It counts the Arrow record batches the worker process delivers to the main process, each by
/// the sum of the lengths of its buffers, before any encoding for the client: the count is the
/// same whatever format the client asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultByteCount {
    maximum: ByteSize,
    counted: u64,
}

impl ResultByteCount {
    /// A count at zero against `maximum`.
    #[must_use]
    pub const fn new(maximum: ByteSize) -> Self {
        Self {
            maximum,
            counted: 0,
        }
    }

    /// Adds a record batch whose buffers have `buffer_lengths` bytes in all.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::ResultBytes`] once the bytes counted are over the maximum: the
    /// execution is cancelled.
    pub const fn count_batch(&mut self, buffer_lengths: u64) -> Result<(), LimitRejection> {
        self.counted = self.counted.saturating_add(buffer_lengths);
        if self.counted > self.maximum.bytes() {
            Err(LimitRejection::ResultBytes)
        } else {
            Ok(())
        }
    }

    /// The bytes counted so far.
    #[must_use]
    pub const fn counted(&self) -> u64 {
        self.counted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(max_result_bytes: u64) -> ExecutionLimits {
        ExecutionLimits::new(
            Duration::from_secs(30),
            1_000,
            ByteSize::new(max_result_bytes),
            ByteSize::new(4 << 30),
            ByteSize::new(8 << 30),
        )
    }

    #[test]
    fn lim_6_2_the_bytes_of_the_batches_add_up_to_the_maximum() {
        let mut count = limits(100).result_byte_count();
        assert_eq!(count.count_batch(60), Ok(()));
        assert_eq!(count.count_batch(40), Ok(()));
        assert_eq!(count.counted(), 100);
        assert_eq!(count.count_batch(1), Err(LimitRejection::ResultBytes));
    }

    #[test]
    fn lim_6_2_a_single_batch_over_the_maximum_is_refused() {
        let mut count = limits(100).result_byte_count();
        assert_eq!(
            count.count_batch(u64::MAX),
            Err(LimitRejection::ResultBytes)
        );
        assert_eq!(count.counted(), u64::MAX);
    }

    #[test]
    fn lim_6_3_memory_and_temporary_disk_are_those_given() {
        let limits = limits(1);
        assert_eq!(limits.worker_memory(), ByteSize::new(4 << 30));
        assert_eq!(limits.worker_temp(), ByteSize::new(8 << 30));
    }
}
