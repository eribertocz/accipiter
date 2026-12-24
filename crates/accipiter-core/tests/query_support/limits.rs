//! The test implementation of the limits of requests.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_ports::{
    ByteSize, ConcurrencySlot, ExecutionLimits, LimitRejection, LimitedUser, PlanLimits,
    RequestLimits,
};

use super::Pace;

/// Limits of a lane of 10 seconds and 100 rows; a rejection can be set.
#[derive(Default)]
pub struct TestLimits {
    pub refusal: Mutex<Option<LimitRejection>>,
    pub admitted: AtomicU32,
    /// Refuses the lists of a search by value.
    pub lists_refusal: Mutex<Option<LimitRejection>>,
    /// How many lists each search by value took.
    pub lists: Mutex<Vec<usize>>,
    pub released: Arc<AtomicU32>,
    pub max_result_bytes: Mutex<Option<u64>>,
    /// The maximum of rows of the lane, in place of 100.
    pub max_rows: Mutex<Option<u64>>,
    pub pace: Pace,
}

impl RequestLimits for TestLimits {
    fn admit_rate(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        self.pace.pass();
        self.admitted.fetch_add(1, Ordering::SeqCst);
        self.refusal.lock().unwrap().map_or(Ok(()), Err)
    }

    fn admit_lists(&self, _user: &LimitedUser, lists: usize) -> Result<(), LimitRejection> {
        self.lists.lock().unwrap().push(lists);
        self.lists_refusal.lock().unwrap().map_or(Ok(()), Err)
    }

    fn admit_concurrent(&self, _user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        let released = Arc::clone(&self.released);
        Ok(ConcurrencySlot::new(Box::new(move || {
            released.fetch_add(1, Ordering::SeqCst);
        })))
    }

    fn execution_limits(&self, _user: &LimitedUser, plan: PlanLimits) -> ExecutionLimits {
        let lane_timeout = Duration::from_secs(10);
        let lane_rows = self.max_rows.lock().unwrap().unwrap_or(100);
        let bytes = self.max_result_bytes.lock().unwrap().unwrap_or(1 << 30);
        ExecutionLimits::new(
            plan.timeout
                .map_or(lane_timeout, |timeout| timeout.min(lane_timeout)),
            plan.max_rows.map_or(lane_rows, |rows| rows.min(lane_rows)),
            ByteSize::new(bytes),
            ByteSize::new(1 << 30),
            ByteSize::new(1 << 30),
        )
    }
}
