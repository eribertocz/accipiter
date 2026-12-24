//! The withdrawals and the purges of replicas wired as `serve` wires them, with the result cache on
//! (CCH-6, CCH-7, SES-6.8): test cases 20 and 22 of `spec/behavior/cache.md`.

use accipiter_core::interfaces::PurgeRange;

use super::local::run_on_p1;
use super::observe::{cache_usage, purge, refused};
use super::replica::Replica;
use super::run::{Kind, Run};
use super::{P1, P2, P3, one_at_a_time, runs_on_p1};

/// The entries of the memory tier of `replica`, whose shared tier answers, and its last mark.
fn entries(run: &Run, replica: &Replica) -> (u64, Option<u64>) {
    let usage = run.runtime.block_on(cache_usage(&replica.path)).unwrap();
    assert!(usage.shared.is_some_and(|shared| shared.available));
    (usage.memory.entries, usage.last_mark)
}

/// Purges `table` at `replica`: the mark, the entries it removed there, and whether the publication
/// has the table.
fn purged(run: &Run, replica: &Replica, table: &str) -> (u64, u64, Option<bool>) {
    let range = PurgeRange::Table(table.to_owned());
    let purge = run.runtime.block_on(purge(&replica.path, range));
    let purged = &purge.purged;
    (purged.mark, purged.removed_here, purge.table_in_publication)
}

// Covers: behavior/cache.md#20
#[test]
fn ses_6_8_a_withdrawn_publication_leaves_the_cache_with_the_read_of_the_pointer() {
    let Some(run) = run_on_p1("cache-withdrawal").map(|run| run.cached(true)) else {
        return;
    };
    let replica = run.replica("replica");
    for _ in 0..2 {
        run.ask(&replica, None).assert_only(P1, "P1");
    }
    assert_eq!(entries(&run, &replica), (1, Some(0)));
    run.publish(P2, Kind::Valid);
    run.read_pointer(&replica);
    run.ask(&replica, None).assert_only(P2, "P2");
    assert_eq!(entries(&run, &replica), (2, Some(0)));
    let ticket = run.open_session(&replica);
    run.withdraw(P2, P3);
    run.read_pointer(&replica);
    let code = run.runtime.block_on(refused(&replica.path, Some(&ticket)));
    assert_eq!(code, "ACC_SES_PUBLICATION_WITHDRAWN");
    assert_eq!(entries(&run, &replica), (1, Some(0)), "that of P1");
    run.ask(&replica, None)
        .assert_only(P3, "after the withdrawal");
    assert_eq!(
        run.system_actions(&replica),
        ["cache_publication_withdrawn"]
    );
    assert_eq!(run.events.alarms(), Vec::<String>::new());
}

// Covers: behavior/cache.md#22
#[test]
fn cch_7_4_a_purge_of_a_table_of_the_publication_empties_its_entries() {
    let Some(run) = run_on_p1("cache-purge").map(|run| run.cached(true)) else {
        return;
    };
    let replica = run.replica("replica");
    run.ask(&replica, None).assert_only(P1, "before");
    assert_eq!(purged(&run, &replica, "no.table"), (1, 0, Some(false)));
    // Its `physical` is not its `name` (RCP-2.3).
    let physical = purged(&run, &replica, "shop.orders__4f6c20f8");
    assert_eq!(physical, (2, 0, Some(false)));
    assert_eq!(purged(&run, &replica, "shop.orders"), (3, 1, Some(true)));
    run.ask(&replica, None).assert_only(P1, "computed again");
    assert_eq!(entries(&run, &replica), (1, Some(3)));
}

// Covers: behavior/cache.md#22
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn cch_7_4b_a_purge_and_a_withdrawal_reach_the_other_replica_with_its_pointer() {
    let _turn = one_at_a_time();
    for run in runs_on_p1("cache-replicas") {
        let run = run.cached(true);
        let replicas = [run.replica("first"), run.replica("second")];
        for replica in &replicas {
            run.ask(replica, None).assert_only(P1, "before");
            assert_eq!(entries(&run, replica).0, 1);
        }
        let (mark, removed, _) = purged(&run, &replicas[0], "shop.orders");
        assert_eq!(removed, 1);
        assert_eq!(entries(&run, &replicas[1]).0, 1, "not told yet");
        run.read_pointer(&replicas[1]);
        assert_eq!(entries(&run, &replicas[1]), (0, Some(mark)));
        run.ask(&replicas[1], None)
            .assert_only(P1, "computed again");
        run.withdraw(P1, P2);
        run.read_pointer(&replicas[1]);
        assert_eq!(entries(&run, &replicas[1]), (0, Some(mark)));
        run.ask(&replicas[1], None)
            .assert_only(P2, "after the withdrawal");
        // One that starts knows both before it serves.
        let started = run.replica("third");
        assert_eq!(entries(&run, &started), (0, Some(mark)));
        run.ask(&started, None).assert_only(P2, "at start");
        assert_eq!(entries(&run, &started).0, 1);
    }
}
