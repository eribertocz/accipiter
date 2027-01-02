//! The test implementation of the limits of requests.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_ports::{
    AskedTurn, ByteSize, ConcurrencySlot, Consumption, ExecutionLimits, ExecutionTurn,
    LimitRejection, LimitedUser, LimitsReading, LimitsStatus, PlanLimits, PortFuture, QueuedTurn,
    RequestLimits, SourceAnswer, UserLimits, UserStanding,
};

use super::Pace;

/// Limits of a lane of 10 seconds and 100 rows; a rejection can be set.
#[derive(Default)]
pub struct TestLimits {
    pub refusal: Mutex<Option<LimitRejection>>,
    pub admitted: AtomicU32,
    /// Refuses for the daily quota.
    pub quota_refusal: Mutex<Option<LimitRejection>>,
    /// Refuses for the simultaneous requests.
    pub concurrency_refusal: Mutex<Option<LimitRejection>>,
    /// Refuses the lists of a search by value.
    pub lists_refusal: Mutex<Option<LimitRejection>>,
    /// How many lists each search by value took.
    pub lists: Mutex<Vec<usize>>,
    pub released: Arc<AtomicU32>,
    /// The most simultaneous requests, when they are counted: `free_slot` gives no more.
    pub simultaneous: Mutex<Option<usize>>,
    /// Those that run, and the most that ever did.
    pub simultaneous_now: Arc<Mutex<(usize, usize)>>,
    pub max_result_bytes: Mutex<Option<u64>>,
    /// The maximum of rows of the lane, in place of 100.
    pub max_rows: Mutex<Option<u64>>,
    /// The state an operator reads.
    pub status: Mutex<LimitsStatus>,
    pub pace: Pace,
    pub turns: Arc<TestTurns>,
}

/// The turns of the test limits: given at once, or in a queue the test controls.
#[derive(Default)]
pub struct TestTurns {
    pub refusal: Mutex<Option<LimitRejection>>,
    /// The sources each query that asked for its turn reads.
    pub asked: Mutex<Vec<BTreeSet<String>>>,
    /// How many queries a worker process took.
    pub begun: AtomicU32,
    /// What each query told of its sources as its turn ended.
    pub ended: Mutex<Vec<SourceAnswer>>,
    /// Whether a query that asks from now on waits.
    pub queueing: AtomicBool,
    /// The maximum wait, in place of 10 seconds.
    pub longest_wait: Mutex<Option<Duration>>,
    waiting: Mutex<Vec<Arc<TestWait>>>,
}

/// One query that waits for [`TestTurns::give`].
#[derive(Default)]
struct TestWait {
    given: Mutex<Option<LimitRejection>>,
    notify: tokio::sync::Notify,
}

impl TestTurns {
    /// The queries that wait.
    pub fn waiting(&self) -> usize {
        self.waiting.lock().unwrap().len()
    }

    /// Gives its turn to the first query that waits.
    pub fn give(&self) {
        let first = self.waiting.lock().unwrap().remove(0);
        first.notify.notify_one();
    }

    /// Refuses the first query that waits.
    pub fn refuse(&self, rejection: LimitRejection) {
        let first = self.waiting.lock().unwrap().remove(0);
        *first.given.lock().unwrap() = Some(rejection);
        first.notify.notify_one();
    }

    fn turn(self: &Arc<Self>) -> ExecutionTurn {
        let (turns, begun) = (Arc::clone(self), Arc::clone(self));
        ExecutionTurn::new(Box::new(move |answer| {
            turns.ended.lock().unwrap().push(answer);
        }))
        .beginning(Box::new(move || {
            begun.begun.fetch_add(1, Ordering::SeqCst);
        }))
    }
}

/// A place in the queue of [`TestTurns`].
struct TestQueued {
    turns: Arc<TestTurns>,
    wait: Arc<TestWait>,
}

impl fmt::Debug for TestQueued {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TestQueued")
    }
}

impl QueuedTurn for TestQueued {
    fn turn(&mut self) -> PortFuture<'_, Result<ExecutionTurn, LimitRejection>> {
        Box::pin(async {
            self.wait.notify.notified().await;
            let refused = self.wait.given.lock().unwrap().take();
            refused.map_or_else(|| Ok(self.turns.turn()), Err)
        })
    }

    fn position(&self) -> Option<u64> {
        let waiting = self.turns.waiting.lock().unwrap();
        let before = waiting
            .iter()
            .position(|wait| Arc::ptr_eq(wait, &self.wait))?;
        u64::try_from(before + 1).ok()
    }

    fn longest_wait(&self) -> Duration {
        let longest = *self.turns.longest_wait.lock().unwrap();
        longest.unwrap_or(Duration::from_secs(10))
    }

    fn timed_out(&self) -> LimitRejection {
        LimitRejection::QueueTimeout {
            retry_after_seconds: 7,
        }
    }
}

impl Drop for TestQueued {
    fn drop(&mut self) {
        let mut waiting = self.turns.waiting.lock().unwrap();
        waiting.retain(|wait| !Arc::ptr_eq(wait, &self.wait));
    }
}

impl LimitsReading for TestLimits {
    fn status(&self) -> LimitsStatus {
        self.status.lock().unwrap().clone()
    }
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
        if let Some(refusal) = *self.concurrency_refusal.lock().unwrap() {
            return Err(refusal);
        }
        let released = Arc::clone(&self.released);
        let now = Arc::clone(&self.simultaneous_now);
        {
            let mut now = now.lock().unwrap();
            now.0 += 1;
            now.1 = now.1.max(now.0);
        }
        Ok(ConcurrencySlot::new(Box::new(move || {
            now.lock().unwrap().0 -= 1;
            released.fetch_add(1, Ordering::SeqCst);
        })))
    }

    fn free_slot(&self, user: &LimitedUser) -> Option<ConcurrencySlot> {
        let most = self.simultaneous.lock().unwrap().unwrap_or(usize::MAX);
        if self.simultaneous_now.lock().unwrap().0 >= most {
            return None;
        }
        self.admit_concurrent(user).ok()
    }

    fn admit_quota(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        self.quota_refusal.lock().unwrap().map_or(Ok(()), Err)
    }

    fn standing(&self, user: &LimitedUser) -> UserStanding {
        let quota = (user.lane().as_str() == "external").then_some(1_800);
        UserStanding {
            limits: UserLimits {
                requests_per_minute: NonZeroU64::new(60).unwrap(),
                concurrent_requests: NonZeroU64::new(4).unwrap(),
                daily_quota_seconds: quota.and_then(NonZeroU64::new),
            },
            consumption: Consumption {
                requests_last_minute: 3,
                concurrent_requests: 1,
                quota_seconds_used: quota.map(|quota| quota / 2),
            },
        }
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

    fn ask_turn(
        &self,
        _user: &LimitedUser,
        sources: &BTreeSet<String>,
    ) -> Result<AskedTurn, LimitRejection> {
        self.turns.asked.lock().unwrap().push(sources.clone());
        if let Some(refusal) = *self.turns.refusal.lock().unwrap() {
            return Err(refusal);
        }
        if !self.turns.queueing.load(Ordering::SeqCst) {
            return Ok(AskedTurn::Now(self.turns.turn()));
        }
        let wait = Arc::new(TestWait::default());
        self.turns.waiting.lock().unwrap().push(Arc::clone(&wait));
        Ok(AskedTurn::Queued(Box::new(TestQueued {
            turns: Arc::clone(&self.turns),
            wait,
        })))
    }
}
