//! The turn of a query in the worker processes of its lane: asked at stage 7, given at once or
//! after a wait in the queue of the lane, and held while the query runs (LIM-3.2, LIM-5, LIM-9).

use std::fmt;
use std::time::Duration;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};

use super::LimitRejection;
use crate::{ExecutionFailure, PortFuture};

/// What the end of a query tells of the sources it reads (LIM-9.2 to LIM-9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceAnswer {
    /// The sources answered: they gave data, or the query had an error of its own (LIM-9.3).
    Answered,
    /// A source did not answer, `ACC_EXD_SOURCE_UNAVAILABLE`: the one named, when the executor
    /// names it (LIM-9.1a).
    Unavailable(Option<String>),
    /// Nothing: the query ended before the sources answered (LIM-9.3).
    Untold,
}

impl SourceAnswer {
    /// What `outcome` tells, when the query `gave_data` or not (LIM-9.3).
    #[must_use]
    pub fn of(outcome: &Result<(), ExecutionFailure>, gave_data: bool) -> Self {
        match outcome {
            Err(ExecutionFailure::SourceUnavailable { source }) => {
                Self::Unavailable(source.clone())
            }
            Ok(()) => Self::Answered,
            Err(failure) if gave_data || is_of_the_query(failure) => Self::Answered,
            Err(_) => Self::Untold,
        }
    }
}

/// Whether `failure` is an error of the query itself, which the engine gives after it read the
/// sources: a Menura error raised by the SQL, an exhaustion of resources, or any other error of
/// the engine (LIM-9.3).
const fn is_of_the_query(failure: &ExecutionFailure) -> bool {
    matches!(
        failure,
        ExecutionFailure::Runtime(_)
            | ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded)
            | ExecutionFailure::Accipiter(
                ErrorCode::ExdResourcesExceeded | ErrorCode::ExdEngineError
            )
            | ExecutionFailure::Engine {
                code: ErrorCode::ExdResourcesExceeded | ErrorCode::ExdEngineError,
                ..
            }
    )
}

/// The turn of one query: a worker process of its lane, and a place in each source it reads
/// (LIM-9.1a). They are free again once it ends or is dropped.
pub struct ExecutionTurn {
    begin: Option<Box<dyn FnOnce() + Send>>,
    end: Option<Box<dyn FnOnce(SourceAnswer) + Send>>,
}

impl ExecutionTurn {
    /// A turn that runs `end` once, with what its query told of its sources.
    #[must_use]
    pub fn new(end: Box<dyn FnOnce(SourceAnswer) + Send>) -> Self {
        Self {
            begin: None,
            end: Some(end),
        }
    }

    /// The same turn, which runs `begin` when a worker process takes its query (LIM-4.4a).
    #[must_use]
    pub fn beginning(mut self, begin: Box<dyn FnOnce() + Send>) -> Self {
        self.begin = Some(begin);
        self
    }

    /// Tells that a worker process takes the query now. A turn that ends without it executed
    /// nothing: the request found its result in the cache, or an execution to share (LIM-3.4a).
    pub fn begin(&mut self) {
        if let Some(begin) = self.begin.take() {
            begin();
        }
    }

    /// Ends the turn with what its query told of its sources. A turn that is only dropped tells
    /// nothing.
    pub fn end(mut self, answer: SourceAnswer) {
        self.finish(answer);
    }

    fn finish(&mut self, answer: SourceAnswer) {
        if let Some(end) = self.end.take() {
            end(answer);
        }
    }
}

impl Drop for ExecutionTurn {
    fn drop(&mut self) {
        self.finish(SourceAnswer::Untold);
    }
}

impl fmt::Debug for ExecutionTurn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ExecutionTurn")
    }
}

/// How a query that asked for its turn goes on.
#[derive(Debug)]
pub enum AskedTurn {
    /// It can run at once: it never entered the queue (LIM-5.1).
    Now(ExecutionTurn),
    /// It waits in the queue of its lane.
    Queued(Box<dyn QueuedTurn>),
}

/// A query that waits in the queue of its lane. Dropping it withdraws it from the queue
/// (LIM-8.2).
pub trait QueuedTurn: Send + Sync + fmt::Debug {
    /// Waits for the turn, however long it takes.
    ///
    /// The error is [`LimitRejection::SourceCircuitOpen`] when the circuit breaker of a source of
    /// the query opened meanwhile (LIM-9.2).
    fn turn(&mut self) -> PortFuture<'_, Result<ExecutionTurn, LimitRejection>>;

    /// The turns of the ring given before its own, plus 1, if nobody else comes (LIM-11.2);
    /// `None` once it left the queue.
    fn position(&self) -> Option<u64>;

    /// The maximum wait in the queue of its lane (LIM-5.2).
    fn longest_wait(&self) -> Duration;

    /// The rejection of a wait over that maximum, `ACC_LIM_QUEUE_TIMEOUT` (LIM-5.2).
    fn timed_out(&self) -> LimitRejection;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::EngineDetail;

    fn told(outcome: &Result<(), ExecutionFailure>, gave_data: bool) -> SourceAnswer {
        SourceAnswer::of(outcome, gave_data)
    }

    #[test]
    fn lim_9_3_a_source_answered_when_it_gave_data_or_an_error_of_the_query() {
        assert_eq!(told(&Ok(()), false), SourceAnswer::Answered);
        let engine = ExecutionFailure::Engine {
            code: ErrorCode::ExdEngineError,
            detail: EngineDetail::new("x".to_owned()),
        };
        for failure in [
            ExecutionFailure::Runtime("RDER-01".to_owned()),
            ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded),
            ExecutionFailure::Accipiter(ErrorCode::ExdResourcesExceeded),
            engine,
        ] {
            assert_eq!(told(&Err(failure), false), SourceAnswer::Answered);
        }
        let timeout = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
        assert_eq!(told(&Err(timeout), true), SourceAnswer::Answered);
    }

    #[test]
    fn lim_9_3_any_other_end_tells_nothing_of_the_source() {
        for failure in [
            ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded),
            ExecutionFailure::Execution(ExecutionCode::PinnedVersionMismatch),
            ExecutionFailure::Cancelled,
            ExecutionFailure::Accipiter(ErrorCode::ExdWorkerLost),
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
            ExecutionFailure::ResultSchemaMismatch,
        ] {
            assert_eq!(told(&Err(failure), false), SourceAnswer::Untold);
        }
    }

    #[test]
    fn lim_9_1a_the_source_that_failed_is_the_one_the_executor_names() {
        let named = ExecutionFailure::SourceUnavailable {
            source: Some("gold".to_owned()),
        };
        assert_eq!(
            told(&Err(named), true),
            SourceAnswer::Unavailable(Some("gold".to_owned()))
        );
        let unnamed = ExecutionFailure::SourceUnavailable { source: None };
        assert_eq!(told(&Err(unnamed), false), SourceAnswer::Unavailable(None));
    }

    #[test]
    fn lim_9_4_a_source_refused_without_asking_it_tells_nothing_of_it() {
        let refused = ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable);
        assert_eq!(told(&Err(refused), false), SourceAnswer::Untold);
    }

    #[test]
    fn lim_4_4a_a_turn_tells_once_that_its_query_began() {
        let begun = Arc::new(Mutex::new(0));
        let turn = || {
            let begun = Arc::clone(&begun);
            ExecutionTurn::new(Box::new(|_| ()))
                .beginning(Box::new(move || *begun.lock().unwrap() += 1))
        };
        drop(turn());
        assert_eq!(*begun.lock().unwrap(), 0, "it never ran");
        let mut turn = turn();
        turn.begin();
        turn.begin();
        assert_eq!(*begun.lock().unwrap(), 1);
    }

    #[test]
    fn lim_9_3_a_turn_ends_once_and_a_dropped_one_tells_nothing() {
        let ends = Arc::new(Mutex::new(Vec::new()));
        let turn = || {
            let ends = Arc::clone(&ends);
            ExecutionTurn::new(Box::new(move |answer| ends.lock().unwrap().push(answer)))
        };
        turn().end(SourceAnswer::Answered);
        drop(turn());
        assert_eq!(
            *ends.lock().unwrap(),
            [SourceAnswer::Answered, SourceAnswer::Untold]
        );
    }
}
