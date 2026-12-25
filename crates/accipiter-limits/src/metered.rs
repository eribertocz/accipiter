//! The turn of a query whose user has a daily quota: it adds the time a worker process spends on
//! the query, from the moment it takes it until it ends, however it ends (LIM-4.4a).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{
    AskedTurn, Clock, ExecutionTurn, LimitRejection, LimitedUser, PortFuture, QueuedTurn,
};

use crate::DailyQuota;

/// What adds the time of one query to the count of its user.
#[derive(Clone)]
pub struct Meter {
    quota: Arc<DailyQuota>,
    user: LimitedUser,
    clock: Arc<dyn Clock>,
}

impl Meter {
    /// The meter of a query of `user`, timed by `clock`, which `quota` counts.
    pub fn new(quota: &Arc<DailyQuota>, user: &LimitedUser, clock: &Arc<dyn Clock>) -> Self {
        Self {
            quota: Arc::clone(quota),
            user: user.clone(),
            clock: Arc::clone(clock),
        }
    }

    /// `asked`, whose turn this meter times.
    pub fn asked(self, asked: AskedTurn) -> AskedTurn {
        match asked {
            AskedTurn::Now(turn) => AskedTurn::Now(self.turn(turn)),
            AskedTurn::Queued(queued) => AskedTurn::Queued(Box::new(Metered {
                queued,
                meter: self,
            })),
        }
    }

    /// `turn`, timed. A turn whose query never began adds nothing (LIM-3.3, LIM-3.4a). The time
    /// counts before the process is free, so that nobody sees one without the other.
    fn turn(&self, turn: ExecutionTurn) -> ExecutionTurn {
        let meter = self.clone();
        let began = Arc::new(Mutex::new(None));
        let begins = (Arc::clone(&began), Arc::clone(&self.clock));
        let ended = ExecutionTurn::new(Box::new(move |answer| {
            let began = began.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(began) = began {
                let spent = meter.clock.now_monotonic().duration_since(began);
                meter.quota.add(&meter.user, spent);
            }
            turn.end(answer);
        }));
        ended.beginning(Box::new(move || {
            let (began, clock) = begins;
            let mut began = began.lock().unwrap_or_else(PoisonError::into_inner);
            *began = Some(clock.now_monotonic());
        }))
    }
}

/// A query in the queue of its lane, whose turn is timed once it comes. Its wait never counts.
struct Metered {
    queued: Box<dyn QueuedTurn>,
    meter: Meter,
}

impl fmt::Debug for Metered {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.queued.fmt(formatter)
    }
}

impl QueuedTurn for Metered {
    fn turn(&mut self) -> PortFuture<'_, Result<ExecutionTurn, LimitRejection>> {
        Box::pin(async {
            let turn = self.queued.turn().await?;
            Ok(self.meter.turn(turn))
        })
    }

    fn position(&self) -> Option<u64> {
        self.queued.position()
    }

    fn longest_wait(&self) -> Duration {
        self.queued.longest_wait()
    }

    fn timed_out(&self) -> LimitRejection {
        self.queued.timed_out()
    }
}
