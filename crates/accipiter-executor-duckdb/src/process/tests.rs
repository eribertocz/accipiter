//! EXD-6.3 and SES-3.3 on frames given by the test, in the place of those of a process.

use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Sender, channel};

use accipiter_ports::UtcTimestamp;
use arrow::datatypes::Schema;

use super::*;

/// A clock that moves one second at each reading.
#[derive(Debug, Default)]
struct SecondsClock(AtomicU64);

impl Clock for SecondsClock {
    fn now_utc(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(0)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        let seconds = self.0.fetch_add(1, Ordering::SeqCst);
        MonotonicInstant::from_origin(Duration::from_secs(seconds))
    }
}

impl SecondsClock {
    /// How many times it was read.
    fn readings(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The frames of a process that sent `sent`, whose channel stays open while the sender lives.
fn frames(sent: Vec<Frame<Report>>) -> (Sender<ReadFrame>, Receiver<ReadFrame>) {
    let (sender, receiver) = channel();
    for frame in sent {
        sender.send(Ok(Some(frame))).unwrap();
    }
    (sender, receiver)
}

fn batch() -> Frame<Report> {
    Frame::Batch(RecordBatch::new_empty(Arc::new(Schema::empty())))
}

/// The outcome of a cancelled query whose process sent `sent`, with a grace of three seconds,
/// and how many times the clock was read.
fn cancelled(sent: Vec<Frame<Report>>, stopping: bool) -> (RunFailure, u64) {
    let (_open, frames) = frames(sent);
    let clock = SecondsClock::default();
    let stopping = AtomicBool::new(stopping);
    let grace = Grace {
        period: Duration::from_secs(3),
        stopping: &stopping,
    };
    let outcome = confirmation(&frames, ExecutionError::Cancelled, &clock, grace);
    (outcome, clock.readings())
}

#[test]
fn exd_6_3_the_batches_that_arrive_after_a_cancellation_are_dropped() {
    let interrupted = Report::Failed(QueryFailure::Interrupted);
    for end in [interrupted, Report::Finished] {
        let sent = vec![batch(), batch(), Frame::Message(end)];
        let stopped = RunFailure::Stopped(ExecutionError::Cancelled);
        assert_eq!(cancelled(sent, false).0, stopped);
    }
}

#[test]
fn exd_6_3_a_process_has_the_grace_period_to_confirm() {
    let unconfirmed = RunFailure::Unconfirmed(ExecutionError::Cancelled);
    // Asked at 0 seconds, it still may confirm at 1, 2 and 3, and no longer at 4.
    assert_eq!(cancelled(vec![batch()], false), (unconfirmed, 5));
}

#[test]
fn adm_10_3_a_stop_ends_the_wait_for_a_confirmation_at_once() {
    let unconfirmed = RunFailure::Unconfirmed(ExecutionError::Cancelled);
    assert_eq!(cancelled(Vec::new(), true), (unconfirmed, 2));
}

#[test]
fn ses_3_3_the_time_zone_names_are_waited_for_until_the_timeout() {
    let clock = SecondsClock::default();
    let timeout = Duration::from_secs(3);
    let (open, waiting) = frames(Vec::new());
    assert_eq!(
        names_within(&waiting, timeout, &clock),
        Err(RunFailure::Lost)
    );
    assert_eq!(clock.readings(), 5);
    let names = vec!["Europe/Madrid".to_owned()];
    let answer = Frame::Message(Report::TimeZoneNames(names.clone()));
    open.send(Ok(Some(answer))).unwrap();
    assert_eq!(names_within(&waiting, timeout, &clock), Ok(names));
}

#[test]
fn ses_3_3_a_failure_to_read_the_time_zone_names_is_that_of_the_engine() {
    let failure = QueryFailure::Engine("no time zones".to_owned());
    let (_open, sent) = frames(vec![Frame::Message(Report::Failed(failure.clone()))]);
    assert_eq!(
        names_within(&sent, Duration::from_secs(3), &SecondsClock::default()),
        Err(RunFailure::Query(failure))
    );
}
