//! The counts of several replicas over one work place, day after day (DIS-4.4a, DIS-4.4b).

mod doubles;

use std::sync::atomic::Ordering;

use accipiter_ports::{TestClock, UtcTimestamp};

use super::*;
use doubles::Shared;

/// 2027-01-15T12:00:00Z.
const NOON: i128 = 1_800_014_400_000_000_000;
const HOUR: Duration = Duration::from_secs(3_600);

/// One replica, its clock and the work place it shares.
struct Replica {
    usage: Usage<Shared>,
    clock: Arc<TestClock>,
}

impl Replica {
    fn start(work: &Shared, clock: &Arc<TestClock>, name: &str) -> Self {
        let injected = Arc::clone(clock) as Arc<dyn Clock>;
        Self {
            usage: Usage::new(work.clone(), injected, name.to_owned()),
            clock: Arc::clone(clock),
        }
    }

    fn alone(work: &Shared) -> Self {
        Self::start(work, &clock(), "a")
    }

    fn ask(&self, times: usize) {
        for _ in 0..times {
            let (metric, field) = (["ENERGY".to_owned()], ["ZONES.NAME".to_owned()]);
            self.usage.count(&metric, &field);
        }
    }
}

fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOON)))
}

fn energy(replica: &Replica) -> u64 {
    replica.usage.table().metric("ENERGY")
}

#[tokio::test]
async fn dis_4_4a_the_replicas_write_a_day_when_it_ends_and_add_it_up_an_hour_later() {
    let (work, clock) = (Shared::default(), clock());
    let replicas = ["a", "b"].map(|name| Replica::start(&work, &clock, name));
    replicas[0].ask(2);
    replicas[1].ask(3);
    clock.advance(HOUR * 12);
    for replica in &replicas {
        replica.usage.advance().await;
        assert_eq!(energy(replica), 0);
    }
    assert_eq!(
        work.0.keys(),
        ["usage/2027-01-15/a.json", "usage/2027-01-15/b.json"]
    );
    clock.advance(HOUR);
    for replica in &replicas {
        replica.usage.advance().await;
        let table = replica.usage.table();
        assert_eq!((table.metric("ENERGY"), table.field("ZONES.NAME")), (5, 5));
        assert_eq!((table.metric("ZONES.NAME"), table.metric("OTHER")), (0, 0));
    }
    let digests = replicas.map(|replica| replica.usage.table().digest().to_owned());
    assert_eq!(digests[0], digests[1]);
    assert_eq!(digests[0].len(), 64);
}

#[tokio::test]
async fn dis_4_4a_an_orderly_stop_writes_the_day_and_the_next_start_another_object() {
    let (work, clock) = (Shared::default(), clock());
    for name in ["first", "second"] {
        let replica = Replica::start(&work, &clock, name);
        replica.ask(1);
        replica.usage.stop().await;
    }
    Replica::start(&work, &clock, "idle").usage.stop().await;
    let expected = ["first", "second"].map(|name| format!("usage/2027-01-15/{name}.json"));
    assert_eq!(work.0.keys(), expected);
}

#[tokio::test]
async fn dis_4_4a_a_table_adds_30_days_and_the_older_objects_are_deleted() {
    let work = Shared::default();
    let one = r#"{"dimensions":{},"metrics":{"ENERGY":1}}"#;
    for day in ["2026-12-15", "2026-12-16", "2027-01-14", "2027-01-15"] {
        work.0.put(&format!("usage/{day}/z.json"), one);
    }
    work.0.put("usage/2027-01-13/z.json", "not counts");
    work.0.put("usage/other/z.json", one);
    work.0.put("closed-sessions/2026-01-01.json", one);
    let replica = Replica::alone(&work);
    replica.usage.advance().await;
    assert_eq!(energy(&replica), 2);
    let kept = [
        "closed-sessions/2026-01-01.json",
        "usage/2026-12-16/z.json",
        "usage/2027-01-13/z.json",
        "usage/2027-01-14/z.json",
        "usage/2027-01-15/z.json",
        "usage/other/z.json",
    ];
    assert_eq!(work.0.keys(), kept);
}

#[tokio::test]
async fn dis_4_4b_a_table_is_held_until_the_end_of_the_next_day() {
    let work = Shared::default();
    let replica = Replica::alone(&work);
    let mut digests = Vec::new();
    for _ in 0..3 {
        replica.ask(1);
        replica.clock.advance(HOUR * 24);
        replica.usage.advance().await;
        digests.push(replica.usage.table().digest().to_owned());
    }
    let held = |digest: &String| replica.usage.table_of(digest);
    assert!(held(&digests[0]).is_none());
    assert_eq!(held(&digests[1]).unwrap().metric("ENERGY"), 2);
    assert_eq!(held(&digests[2]).unwrap().metric("ENERGY"), 3);
    assert!(held(&"0".repeat(64)).is_none());
    let other = Replica::start(&work, &replica.clock, "late");
    assert!(other.usage.table_of(&digests[2]).is_none());
}

#[tokio::test]
async fn dis_4_4a_without_a_table_every_count_is_zero_and_its_pages_keep_their_order() {
    let replica = Replica::alone(&Shared::default());
    let table = replica.usage.table();
    assert_eq!(*table, UsageTable::default());
    assert_eq!(replica.usage.table_of(table.digest()), Some(table));
}

#[tokio::test]
async fn dis_4_4a_a_store_that_fails_costs_nothing_but_time() {
    let work = Shared::default();
    let replica = Replica::alone(&work);
    replica.ask(1);
    replica.clock.advance(HOUR * 24);
    work.0.down.store(true, Ordering::SeqCst);
    replica.usage.advance().await;
    let calls = work.0.calls.load(Ordering::SeqCst);
    replica.usage.advance().await;
    // Only the write is tried again at once: the reading waits a minute.
    assert_eq!(work.0.calls.load(Ordering::SeqCst), calls + 1);
    work.0.down.store(false, Ordering::SeqCst);
    replica.clock.advance(RETRY_AFTER);
    replica.usage.advance().await;
    assert_eq!(energy(&replica), 1);
}

#[tokio::test]
async fn dis_4_4a_yesterdays_table_orders_until_todays_is_added_up_and_no_longer() {
    let work = Shared::default();
    let replica = Replica::alone(&work);
    replica.ask(1);
    replica.clock.advance(HOUR * 24);
    replica.usage.advance().await;
    work.0.down.store(true, Ordering::SeqCst);
    for expected in [1, 0] {
        replica.clock.advance(HOUR * 24);
        replica.usage.advance().await;
        assert_eq!(energy(&replica), expected);
    }
}

#[tokio::test]
async fn dis_4_4a_the_days_that_cannot_be_written_are_given_up_after_two() {
    let work = Shared::default();
    let replica = Replica::alone(&work);
    work.0.down.store(true, Ordering::SeqCst);
    for _ in 0..4 {
        replica.ask(1);
        replica.clock.advance(HOUR * 24);
        replica.usage.advance().await;
    }
    work.0.down.store(false, Ordering::SeqCst);
    replica.usage.stop().await;
    let expected = ["2027-01-17", "2027-01-18"].map(|day| format!("usage/{day}/a.json"));
    assert_eq!(work.0.keys(), expected);
}

#[tokio::test]
async fn dis_4_4a_neither_a_count_nor_a_search_reads_the_store() {
    let work = Shared::default();
    let replica = Replica::alone(&work);
    std::thread::scope(|scope| {
        for _ in 0..64 {
            scope.spawn(|| {
                replica.ask(1);
                let table = replica.usage.table();
                assert!(replica.usage.table_of(table.digest()).is_some());
            });
        }
    });
    assert_eq!(work.0.calls.load(Ordering::SeqCst), 0);
    replica.clock.advance(HOUR * 24);
    replica.usage.advance().await;
    assert_eq!(energy(&replica), 64);
}
