//! The daily quota of several replicas over one work place, day after day (LIM-4.4a, LIM-4.5).

mod doubles;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use accipiter_ports::{
    AskedTurn, IssuerId, RequestLimits, SourceAnswer, Subject, TestClock, parse_instant,
};

use super::*;
use crate::testing::{Reports, WIDE, count, settings, user};
use crate::{Limits, LimitsSettings};
use doubles::Shared;

/// The quota of every user of the lane `screen`.
const QUOTA_SECONDS: u64 = 60;

const TODAY: &str = "limits/quota/2026-12-25/a.json";

/// Digests that show in a test whose they are.
struct Digests;

impl OwnerDigests for Digests {
    fn owner_digest(&self, issuer_id: &IssuerId, subject: &Subject) -> String {
        format!("k1:{}{}", issuer_id.as_str().len(), subject.as_str().len())
    }
}

/// A technical log that keeps its warnings in `told`.
fn log(told: &Arc<Mutex<Vec<String>>>) -> TechnicalLog {
    let told = Arc::clone(told);
    Arc::new(move |warning: &str| told.lock().unwrap().push(warning.to_owned()))
}

/// One replica, its clock and the work place it shares.
struct Replica {
    limits: Limits,
    sharing: QuotaSharing<Shared>,
    clock: Arc<TestClock>,
    /// The warnings of the technical log.
    told: Arc<Mutex<Vec<String>>>,
}

impl Replica {
    fn start(work: &Shared, clock: &Arc<TestClock>, name: &str) -> Self {
        Self::with(&limited(), work, clock, name)
    }

    fn with(settings: &LimitsSettings, work: &Shared, clock: &Arc<TestClock>, name: &str) -> Self {
        let injected = Arc::clone(clock) as Arc<dyn Clock>;
        let digests = Arc::new(Digests);
        let told = Arc::default();
        let quota = DailyQuota::new("America/La_Paz", digests, Arc::clone(&injected), log(&told));
        let quota = Arc::new(quota);
        let limits = Limits::new(settings, injected, Arc::new(Reports::default()));
        Self {
            limits: limits.with_quota(Arc::clone(&quota)),
            sharing: QuotaSharing::new(work.clone(), quota, name.to_owned()),
            clock: Arc::clone(clock),
            told,
        }
    }

    /// The turn of a query of `user`, which a process is free to run.
    fn turn(&self, user: &LimitedUser) -> accipiter_ports::ExecutionTurn {
        match self.limits.ask_turn(user, &BTreeSet::new()).unwrap() {
            AskedTurn::Now(turn) => turn,
            AskedTurn::Queued(_) => panic!("no process is free"),
        }
    }

    /// Runs a query of `user` for `seconds`.
    fn run(&self, user: &LimitedUser, seconds: u64) {
        let mut turn = self.turn(user);
        turn.begin();
        self.clock.advance(Duration::from_secs(seconds));
        turn.end(SourceAnswer::Answered);
    }

    /// Asks stage 3 for a request of `user`.
    fn ask(&self, user: &LimitedUser) -> Result<(), LimitRejection> {
        self.limits.admit_rate(user)?;
        self.limits.admit_quota(user)
    }

    fn used(&self, user: &LimitedUser) -> Option<u64> {
        self.limits.standing(user).consumption.quota_seconds_used
    }
}

/// The lane `screen` with a quota, and `reports` without one.
fn limited() -> LimitsSettings {
    let mut settings = settings(&[("screen", WIDE), ("reports", WIDE)], 1);
    settings.lanes[0].1.daily_quota_seconds = Some(count(QUOTA_SECONDS));
    settings
}

/// Noon of 2026-12-25 in La Paz: 12 hours before its midnight.
fn noon() -> Arc<TestClock> {
    let noon = parse_instant("2026-12-25T16:00:00Z").unwrap();
    Arc::new(TestClock::new(noon))
}

// Covers: behavior/limits/basic.md#5
#[test]
fn lim_4_4_an_exhausted_quota_answers_acc_lim_quota_with_the_time_until_the_reset() {
    let replica = Replica::start(&Shared::default(), &noon(), "a");
    let ana = user("ana", "screen");
    replica.run(&ana, QUOTA_SECONDS);
    let refused = replica.ask(&ana).unwrap_err();
    assert_eq!(refused.code().text(), "ACC_LIM_QUOTA");
    assert_eq!(refused.retry_after_seconds(), Some(12 * 3_600 - 60));
    assert_eq!(replica.ask(&user("luisa", "screen")), Ok(()));
    replica.clock.advance(Duration::from_mins(12 * 60 - 1));
    assert_eq!(replica.ask(&ana), Ok(()), "midnight in La Paz");
    assert_eq!(replica.used(&ana), Some(0));
}

// Covers: behavior/limits/basic.md#9
#[test]
fn lim_4_4a_a_query_in_progress_goes_over_the_quota_and_the_next_one_is_refused() {
    let replica = Replica::start(&Shared::default(), &noon(), "a");
    let ana = user("ana", "screen");
    replica.run(&ana, 59);
    assert_eq!(replica.ask(&ana), Ok(()));
    let mut long = replica.turn(&ana);
    long.begin();
    replica.clock.advance(Duration::from_secs(90));
    assert_eq!(replica.ask(&ana), Ok(()), "only what ended counts");
    long.end(SourceAnswer::Answered);
    assert_eq!(replica.used(&ana), Some(149));
    assert!(matches!(
        replica.ask(&ana),
        Err(LimitRejection::Quota { .. })
    ));
}

#[test]
fn lim_4_4a_only_the_time_of_a_process_counts_also_when_the_query_fails() {
    let replica = Replica::start(&Shared::default(), &noon(), "a");
    let (ana, second) = (user("ana", "screen"), Duration::from_millis(1_900));
    let found = replica.turn(&ana);
    replica.clock.advance(second);
    found.end(SourceAnswer::Untold);
    assert_eq!(replica.used(&ana), Some(0), "found in the cache");
    let mut cancelled = replica.turn(&ana);
    replica.clock.advance(second);
    cancelled.begin();
    replica.clock.advance(second);
    drop(cancelled);
    assert_eq!(replica.used(&ana), Some(1), "rounded down");
}

#[tokio::test]
async fn lim_4_4a_the_wait_in_the_queue_does_not_count() {
    let replica = Replica::start(&Shared::default(), &noon(), "a");
    let ana = user("ana", "screen");
    let running = replica.turn(&user("luisa", "screen"));
    let AskedTurn::Queued(mut queued) = replica.limits.ask_turn(&ana, &BTreeSet::new()).unwrap()
    else {
        panic!("the only process is busy");
    };
    assert_eq!(queued.position(), Some(1));
    replica.clock.advance(Duration::from_secs(30));
    drop(running);
    let mut turn = queued.turn().await.unwrap();
    turn.begin();
    replica.clock.advance(Duration::from_secs(2));
    drop(turn);
    assert_eq!(replica.used(&ana), Some(2));
}

#[tokio::test]
async fn lim_2_4a_a_user_without_a_quota_is_neither_refused_nor_counted() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    let ana = user("ana", "reports");
    replica.run(&ana, 10 * QUOTA_SECONDS);
    assert_eq!(replica.ask(&ana), Ok(()));
    assert_eq!(replica.used(&ana), None);
    replica.sharing.advance().await;
    assert_eq!(work.0.keys(), [""; 0]);
}

// Covers: behavior/limits/basic.md#6
#[tokio::test]
async fn lim_4_5_a_store_that_does_not_answer_leaves_the_local_count() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    let ana = user("ana", "screen");
    work.0.down.store(true, Ordering::SeqCst);
    replica.sharing.advance().await;
    replica.run(&ana, 30);
    replica.sharing.advance().await;
    assert_eq!(replica.ask(&ana), Ok(()));
    replica.run(&ana, 30);
    assert!(replica.ask(&ana).is_err());
    work.0.down.store(false, Ordering::SeqCst);
    replica.sharing.advance().await;
    let digest = Digests.owner_digest(ana.issuer_id(), ana.subject());
    let written = format!(r#"{{"screen":{{"{digest}":60000}}}}"#);
    assert_eq!(work.0.text(TODAY), Some(written), "nothing was lost");
}

// Covers: behavior/limits/basic.md#10
#[tokio::test]
async fn lim_4_4a_a_quota_consumed_by_halves_is_exhausted_in_both_replicas() {
    let (work, clock) = (Shared::default(), noon());
    let replicas = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    let ana = user("ana", "screen");
    for replica in &replicas {
        replica.run(&ana, QUOTA_SECONDS / 2);
        assert_eq!(replica.ask(&ana), Ok(()));
    }
    // Two rounds of 30 seconds: whatever their order, each has read the other.
    for _ in 0..2 {
        for replica in &replicas {
            replica.sharing.advance().await;
        }
    }
    for replica in &replicas {
        assert_eq!(replica.used(&ana), Some(QUOTA_SECONDS));
        assert!(replica.ask(&ana).is_err());
    }
}

// Covers: behavior/limits/basic.md#11
#[tokio::test]
async fn lim_4_4a_a_replica_that_starts_again_knows_what_was_consumed() {
    let (work, clock) = (Shared::default(), noon());
    let first = Replica::start(&work, &clock, "a");
    let ana = user("ana", "screen");
    first.run(&ana, QUOTA_SECONDS);
    first.sharing.write().await;
    let second = Replica::start(&work, &clock, "b");
    second.sharing.advance().await;
    assert!(second.ask(&ana).is_err());
}

// Covers: behavior/limits/basic.md#12
#[test]
fn lim_4_4a_on_a_day_of_23_hours_the_quota_resets_at_the_next_midnight() {
    let start = parse_instant("2026-03-28T23:00:00Z").unwrap();
    let clock: Arc<TestClock> = Arc::new(TestClock::new(start));
    let quota = DailyQuota::new(
        "Europe/Madrid",
        Arc::new(Digests),
        clock.clone(),
        log(&Arc::default()),
    );
    let ana = user("ana", "screen");
    let hours = |hours: u64| Duration::from_secs(hours * 3_600);
    quota.add(&ana, hours(1));
    let refused = LimitRejection::Quota {
        retry_after_seconds: 23 * 3_600,
    };
    assert_eq!(quota.admit(&ana, count(60)), Err(refused));
    clock.advance(Duration::from_millis(23 * 3_600_000 - 1));
    assert!(quota.admit(&ana, count(60)).is_err());
    clock.advance(Duration::from_millis(1));
    assert_eq!(quota.admit(&ana, count(60)), Ok(()));
}

#[tokio::test]
async fn lim_4_4a_a_replica_writes_only_what_is_new_and_only_its_own_object() {
    let (work, clock) = (Shared::default(), noon());
    let replicas = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    let ana = user("ana", "screen");
    replicas[0].run(&ana, 1);
    for _ in 0..3 {
        replicas[0].sharing.advance().await;
        replicas[1].sharing.advance().await;
    }
    assert_eq!(
        (work.0.keys(), work.0.writes()),
        (vec![TODAY.to_owned()], 1)
    );
    replicas[0].run(&ana, 1);
    replicas[0].sharing.advance().await;
    assert_eq!(work.0.writes(), 2);
    let text = work.0.text(TODAY).unwrap();
    assert!(text.contains(":2000"), "{text}");
    assert!(!text.contains("ana") && !text.contains("company"), "{text}");
}

#[tokio::test]
async fn lim_4_4a_a_write_whose_answer_is_lost_loses_no_count() {
    let work = Shared::default();
    let replica = Replica::start(&work, &noon(), "a");
    let ana = user("ana", "screen");
    for seconds in [2, 3] {
        replica.run(&ana, seconds);
        work.0.loses_answers.store(true, Ordering::SeqCst);
        replica.sharing.advance().await;
        work.0.loses_answers.store(false, Ordering::SeqCst);
        replica.run(&ana, 1);
        replica.sharing.advance().await;
    }
    let text = work.0.text(TODAY).unwrap();
    assert!(text.contains(":7000"), "{text}");
}

#[tokio::test]
async fn lim_4_4a_a_malformed_object_is_left_out_and_the_others_count() {
    let (work, clock) = (Shared::default(), noon());
    let [one, other] = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    let ana = user("ana", "screen");
    work.0.put("limits/quota/2026-12-25/0.json", b"{".to_vec());
    one.run(&ana, 5);
    one.sharing.advance().await;
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(5));
    work.0.put(TODAY, b"[]".to_vec());
    other.sharing.advance().await;
    assert_eq!(other.used(&ana), Some(5), "what was read of it before");
    let told = other.told.lock().unwrap().clone();
    let left_out = |key: &str| format!("a count of the daily quota is left out: malformed: {key}");
    let keys = ["limits/quota/2026-12-25/0.json", TODAY];
    assert_eq!(told, keys.map(left_out), "each object is told once");
}

#[tokio::test]
async fn lim_4_4a_a_day_is_written_after_midnight_and_deleted_two_days_later() {
    let (work, clock) = (Shared::default(), noon());
    let day = Duration::from_hours(24);
    let replica = Replica::start(&work, &clock, "a");
    let ana = user("ana", "screen");
    replica.run(&ana, 5);
    clock.advance(day / 2);
    replica.sharing.advance().await;
    assert_eq!(work.0.keys(), [TODAY], "the 26th in La Paz");
    assert_eq!(replica.used(&ana), Some(0));
    clock.advance(day);
    Replica::start(&work, &clock, "b").sharing.advance().await;
    assert_eq!(work.0.keys(), [""; 0], "the 27th");
}

#[tokio::test]
async fn lim_4_4a_what_ends_after_midnight_counts_in_the_new_day() {
    let work = Shared::default();
    let clock = noon();
    let replica = Replica::start(&work, &clock, "a");
    let ana = user("ana", "screen");
    clock.advance(Duration::from_secs(12 * 3_600 - 10));
    replica.run(&ana, 70);
    assert_eq!(replica.used(&ana), Some(70));
    assert!(replica.ask(&ana).is_err());
}

#[test]
fn lim_3_1_a_request_refused_for_its_quota_does_not_count_in_the_rate() {
    let mut settings = limited();
    settings.lanes[0].1.limits.requests_per_minute = count(2);
    let work = Shared::default();
    let replica = Replica::with(&settings, &work, &noon(), "a");
    let ana = user("ana", "screen");
    replica.run(&ana, QUOTA_SECONDS);
    for _ in 0..5 {
        assert!(matches!(
            replica.ask(&ana),
            Err(LimitRejection::Quota { .. })
        ));
    }
}
