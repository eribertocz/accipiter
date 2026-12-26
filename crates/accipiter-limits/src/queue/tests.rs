mod rotation;

use std::task::{Context, Poll, Waker};

use accipiter_ports::{AlarmChange, CircuitChange, TestClock, UtcTimestamp};

use super::*;
use crate::testing::{Reports, WIDE, count, settings, sources, user};

struct World {
    turns: Turns,
    clock: Arc<TestClock>,
    reports: Arc<Reports>,
}

/// One lane or more, each with `workers` processes, and `maxima` of simultaneous queries.
fn world(lanes: &[&str], workers: u64, maxima: &[(&str, Option<u64>)]) -> World {
    let lanes: Vec<_> = lanes.iter().map(|lane| (*lane, WIDE)).collect();
    let mut settings = settings(&lanes, workers);
    settings.sources = maxima
        .iter()
        .map(|(source, maximum)| ((*source).to_owned(), maximum.map(count)))
        .collect();
    let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
    let reports = Arc::new(Reports::default());
    World {
        turns: Turns::new(&settings, clock.clone(), reports.clone()),
        clock,
        reports,
    }
}

impl World {
    fn ask(&self, who: &str, lane: &str, read: &[&str]) -> Result<AskedTurn, LimitRejection> {
        self.turns.ask(&user(who, lane), &sources(read))
    }

    /// The turn of a query that runs at once.
    fn runs(&self, who: &str, read: &[&str]) -> ExecutionTurn {
        match self.ask(who, "screen", read) {
            Ok(AskedTurn::Now(turn)) => turn,
            other => panic!("{other:?}"),
        }
    }

    /// A query that waits.
    fn waits(&self, who: &str, lane: &str, read: &[&str]) -> Box<dyn QueuedTurn> {
        match self.ask(who, lane, read) {
            Ok(AskedTurn::Queued(queued)) => queued,
            other => panic!("{other:?}"),
        }
    }

    /// Opens the circuit breaker of `source` with five failures.
    fn open(&self, source: &str) {
        for _ in 0..5 {
            self.runs("a", &[source]).end(down(source));
        }
    }
}

fn down(source: &str) -> SourceAnswer {
    SourceAnswer::Unavailable(Some(source.to_owned()))
}

/// What a query that waits received, if anything.
fn received(queued: &mut Box<dyn QueuedTurn>) -> Option<Result<ExecutionTurn, LimitRejection>> {
    match queued
        .turn()
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(given) => Some(given),
        Poll::Pending => None,
    }
}

const fn open_for(retry_after_seconds: u64) -> LimitRejection {
    LimitRejection::SourceCircuitOpen {
        retry_after_seconds,
    }
}

#[test]
fn lim_5_1_a_query_runs_at_once_with_a_free_process_and_waits_without_one() {
    let world = world(&["screen"], 1, &[]);
    let running = world.runs("a", &["gold"]);
    let mut waiting = world.waits("b", "screen", &["gold"]);
    assert_eq!(world.reports.occupancy_of("screen"), Some((1, 1)));
    assert!(received(&mut waiting).is_none());
    world.clock.advance(Duration::from_secs(2));
    running.end(SourceAnswer::Answered);
    assert!(matches!(received(&mut waiting), Some(Ok(_))));
    assert_eq!(world.reports.occupancy_of("screen"), Some((0, 0)));
    let waits = [Duration::ZERO, Duration::from_secs(2)].map(|wait| ("screen".to_owned(), wait));
    assert_eq!(world.reports.waits(), waits);
}

// Covers: behavior/limits/lanes-and-fairness.md#8
#[test]
fn lim_5_1_a_full_queue_refuses_at_once_and_says_when_to_retry() {
    let world = world(&["screen"], 1, &[]);
    let _running = world.runs("a", &[]);
    let _waiting: Vec<_> = (0..60).map(|_| world.waits("a", "screen", &[])).collect();
    assert_eq!(
        world.ask("b", "screen", &[]).unwrap_err(),
        LimitRejection::QueueFull {
            retry_after_seconds: 10
        }
    );
}

#[test]
fn lim_2_3_a_lane_without_worker_processes_serves_nobody_and_takes_no_process_of_another() {
    let world = world(&["screen"], 1, &[]);
    assert_eq!(
        world.ask("a", "unknown", &["gold"]).unwrap_err(),
        LimitRejection::QueueFull {
            retry_after_seconds: 1
        }
    );
    let unknown = Lane::new("unknown".to_owned());
    assert!(world.turns.occupancy(&unknown).is_none());
    assert_eq!(world.reports.occupancy_of("unknown"), None);
    drop(world.runs("a", &["gold"]));
}

#[test]
fn eng_3_10_a_query_that_waits_shows_neither_its_user_nor_its_sources() {
    let world = world(&["screen"], 1, &[]);
    let _running = world.runs("a", &["gold"]);
    let waiting = world.waits("alice", "screen", &["gold"]);
    assert_eq!(format!("{waiting:?}"), "Queued");
}

// Covers: behavior/limits/lanes-and-fairness.md#9
#[test]
fn lim_5_2_a_query_that_waited_too_long_leaves_the_queue_with_its_rejection() {
    let world = world(&["screen"], 1, &[]);
    let running = world.runs("a", &[]);
    let late = world.waits("b", "screen", &[]);
    let mut other = world.waits("c", "screen", &[]);
    assert_eq!(late.longest_wait(), Duration::from_secs(10));
    assert_eq!(
        late.timed_out(),
        LimitRejection::QueueTimeout {
            retry_after_seconds: 10
        }
    );
    drop(late);
    drop(running);
    assert!(matches!(received(&mut other), Some(Ok(_))));
}

#[test]
fn lim_5_2_retry_after_is_never_above_a_minute() {
    let mut lane = settings(&[("screen", WIDE)], 1).lanes[0].1;
    lane.queue_wait = Duration::from_secs(300);
    assert_eq!(lane.retry_after_seconds(), 60);
}

// Covers: behavior/limits/lanes-and-fairness.md#18
#[test]
fn lim_2_5_a_full_lane_never_delays_another() {
    let world = world(&["screen", "agents"], 1, &[("gold", None)]);
    let _agent = world.ask("bot", "agents", &["gold"]).unwrap();
    let _waiting = [(); 5].map(|()| world.waits("bot", "agents", &["gold"]));
    assert!(matches!(
        world.ask("a", "screen", &["gold"]),
        Ok(AskedTurn::Now(_))
    ));
}

#[test]
fn lim_8_2_a_query_withdrawn_after_its_turn_gives_it_back() {
    let world = world(&["screen"], 1, &[]);
    let running = world.runs("a", &[]);
    let gone = world.waits("b", "screen", &[]);
    let mut next = world.waits("c", "screen", &[]);
    assert_eq!(next.position(), Some(2));
    drop(running);
    assert_eq!((gone.position(), next.position()), (None, Some(1)));
    drop(gone);
    assert!(matches!(received(&mut next), Some(Ok(_))));
}

// Covers: behavior/limits/circuit-breaker.md#7
#[test]
fn lim_9_1_a_source_at_its_maximum_holds_back_only_its_own_queries() {
    let world = world(&["screen"], 2, &[("slow", Some(1)), ("fast", None)]);
    let long = world.runs("a", &["slow"]);
    let mut second = world.waits("a", "screen", &["slow"]);
    let other = world.runs("a", &["fast"]);
    let mut both = world.waits("b", "screen", &["fast", "slow"]);
    drop(other);
    assert!(received(&mut second).is_none() && received(&mut both).is_none());
    drop(long);
    let turn = received(&mut second);
    assert!(matches!(turn, Some(Ok(_))));
    assert!(received(&mut both).is_none());
    drop(turn);
    assert!(matches!(received(&mut both), Some(Ok(_))));
}

#[test]
fn lim_9_1_a_place_of_a_source_goes_to_the_waiting_lanes_in_turn() {
    let world = world(&["screen", "external", "agents"], 1, &[("slow", Some(1))]);
    let mut running = Some(world.runs("a", &["slow"]));
    let mut waiting = Vec::new();
    for lane in ["screen", "screen", "agents", "agents", "external"] {
        waiting.push((lane, world.waits("a", lane, &["slow"])));
    }
    let mut order = Vec::new();
    while let Some(turn) = running.take() {
        drop(turn);
        let mut given = None;
        waiting.retain_mut(|(lane, queued)| match received(queued) {
            Some(Ok(turn)) => {
                order.push(*lane);
                given = Some(turn);
                false
            }
            _ => true,
        });
        running = given;
    }
    assert_eq!(order, ["external", "agents", "screen", "agents", "screen"]);
}

// Covers: behavior/limits/circuit-breaker.md#1
// Covers: behavior/limits/circuit-breaker.md#6
#[test]
fn lim_9_2_five_failures_in_a_row_open_the_circuit_breaker_of_that_source_alone() {
    let world = world(&["screen"], 1, &[("gold", None), ("silver", None)]);
    for _ in 0..4 {
        world.runs("a", &["gold"]).end(down("gold"));
    }
    world.runs("a", &["gold"]).end(SourceAnswer::Answered);
    world.open("gold");
    assert_eq!(
        world.ask("a", "screen", &["gold"]).unwrap_err(),
        open_for(10)
    );
    let both = world.ask("a", "screen", &["gold", "silver"]);
    assert_eq!(both.unwrap_err(), open_for(10));
    drop(world.runs("a", &["silver"]));
    world.clock.advance(Duration::from_millis(9_500));
    assert_eq!(
        world.ask("a", "screen", &["gold"]).unwrap_err(),
        open_for(1)
    );
    let circuits = world.turns.circuits();
    let state: Vec<_> = circuits
        .iter()
        .map(|circuit| (circuit.source.as_str(), circuit.retry_after_seconds))
        .collect();
    assert_eq!(state, [("gold", Some(1)), ("silver", None)]);
}

#[test]
fn lim_9_2_a_circuit_breaker_that_opens_refuses_what_waits_for_its_source() {
    let world = world(&["screen"], 1, &[]);
    for _ in 0..4 {
        world.runs("a", &["gold"]).end(down("gold"));
    }
    let last = world.runs("a", &["gold"]);
    let mut gold = world.waits("a", "screen", &["gold", "silver"]);
    let mut silver = world.waits("a", "screen", &["silver"]);
    last.end(down("gold"));
    assert_eq!(received(&mut gold).unwrap().unwrap_err(), open_for(10));
    assert!(matches!(received(&mut silver), Some(Ok(_))));
}

// Covers: behavior/limits/circuit-breaker.md#3
// Covers: behavior/limits/circuit-breaker.md#5
#[test]
fn lim_9_3_one_probe_goes_through_and_its_answer_closes_the_circuit_breaker() {
    let world = world(&["screen"], 4, &[("gold", None)]);
    world.open("gold");
    world.clock.advance(Duration::from_secs(10));
    let mut asked: Vec<_> = (0..10)
        .map(|_| world.ask("a", "screen", &["gold"]))
        .collect();
    let refused = asked.split_off(1);
    assert!(
        refused
            .into_iter()
            .all(|asked| asked.unwrap_err() == open_for(1))
    );
    let Some(Ok(AskedTurn::Now(probe))) = asked.pop() else {
        panic!("the probe runs");
    };
    probe.end(SourceAnswer::Answered);
    drop(world.runs("a", &["gold"]));
}

#[test]
fn lim_9_3_a_probe_that_fails_begins_another_interval_and_one_untold_leaves_its_place() {
    let world = world(&["screen"], 4, &[("gold", None)]);
    world.open("gold");
    world.clock.advance(Duration::from_secs(10));
    drop(world.runs("a", &["gold"]));
    let probe = world.runs("a", &["gold"]);
    probe.end(down("gold"));
    assert_eq!(
        world.ask("a", "screen", &["gold"]).unwrap_err(),
        open_for(10)
    );
    world.clock.advance(Duration::from_secs(10));
    drop(world.runs("a", &["gold"]));
}

#[test]
fn lim_9_3_a_failure_of_a_query_from_before_the_opening_begins_no_other_interval() {
    let world = world(&["screen"], 2, &[("gold", None)]);
    let earlier = world.runs("a", &["gold"]);
    world.open("gold");
    world.clock.advance(Duration::from_secs(4));
    earlier.end(down("gold"));
    assert_eq!(
        world.ask("a", "screen", &["gold"]).unwrap_err(),
        open_for(6)
    );
    assert_eq!(world.reports.circuits().len(), 1);
    world.clock.advance(Duration::from_secs(6));
    drop(world.runs("a", &["gold"]));
}

#[test]
fn lim_9_3_a_probe_withdrawn_from_the_queue_leaves_its_place() {
    let world = world(&["screen"], 1, &[("gold", None)]);
    world.open("gold");
    world.clock.advance(Duration::from_secs(10));
    let _busy = world.runs("a", &["silver"]);
    let probe = world.waits("a", "screen", &["gold"]);
    assert_eq!(
        world.ask("a", "screen", &["gold"]).unwrap_err(),
        open_for(1)
    );
    drop(probe);
    let _next = world.waits("a", "screen", &["gold"]);
}

// Covers: behavior/limits/circuit-breaker.md#4
#[test]
fn lim_9_4_a_query_whose_source_answered_never_opens_the_circuit_breaker() {
    let world = world(&["screen"], 1, &[("gold", None)]);
    for _ in 0..10 {
        world.runs("a", &["gold"]).end(SourceAnswer::Answered);
    }
    drop(world.runs("a", &["gold"]));
    assert_eq!(world.reports.circuits(), []);
}

#[test]
fn lim_9_1a_a_failure_without_a_name_counts_only_for_the_one_source_of_the_query() {
    let world = world(&["screen"], 1, &[]);
    for _ in 0..10 {
        let turn = world.runs("a", &["gold", "silver"]);
        turn.end(SourceAnswer::Unavailable(None));
    }
    for _ in 0..5 {
        world
            .runs("a", &["gold"])
            .end(SourceAnswer::Unavailable(None));
    }
    assert!(world.ask("a", "screen", &["gold"]).is_err());
    drop(world.runs("a", &["silver"]));
}

// Covers: behavior/limits/circuit-breaker.md#8
#[test]
fn lim_9_6_the_alarm_opens_with_the_first_circuit_breaker_and_closes_with_the_last() {
    let world = world(&["screen"], 1, &[]);
    world.open("gold");
    world.open("silver");
    world.clock.advance(Duration::from_secs(10));
    world.runs("a", &["gold"]).end(SourceAnswer::Answered);
    world.runs("a", &["silver"]).end(SourceAnswer::Answered);
    let change = |source: &str, opened, alarm| CircuitChange {
        source: source.to_owned(),
        opened,
        alarm,
    };
    assert_eq!(
        world.reports.circuits(),
        [
            change("gold", true, Some(AlarmChange::Opened)),
            change("silver", true, None),
            change("gold", false, None),
            change("silver", false, Some(AlarmChange::Closed)),
        ]
    );
}
