//! The tier the replicas share, in a local directory (CCH-3.2): the cases of `shared_tier`.

#![cfg(test)]

mod session_pin_support;
mod shared_tier;

use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_ports::{Clock as _, SystemClock};
use session_pin_support::places;
use shared_tier::{Installation, cases};

/// Runs `case` over a new directory. Its replicas share one opening of it: a local place serves
/// one replica (OPS-2.9).
fn run(case: impl AsyncFnOnce(&Installation)) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::SeqCst);
    let name = format!("accipiter-shared-tier-{}-{number}", std::process::id());
    let places = places(&std::env::temp_dir().join(name));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    runtime.unwrap().block_on(async {
        let now = SystemClock::new().now_utc();
        case(&Installation::over(&[places; 3], now).await).await;
    });
}

// Covers: behavior/cache.md#12
// Covers: behavior/cache.md#17
#[test]
fn cch_3_3_another_replica_finds_what_one_computed_in_a_directory() {
    run(cases::another_replica_finds_what_one_computed);
}

// Covers: behavior/cache.md#13
// Covers: behavior/cache.md#14
#[test]
fn cch_4_3_what_does_not_verify_is_removed_in_a_directory() {
    run(cases::what_does_not_verify_is_removed);
}

// Covers: behavior/cache.md#30
#[test]
fn cch_4_2_an_entry_of_another_engine_is_removed_in_a_directory() {
    run(cases::an_entry_of_another_engine_is_removed);
}

// Covers: behavior/cache.md#18
// Covers: behavior/cache.md#31
#[test]
fn cch_4_4_other_keys_do_not_meet_in_a_directory() {
    run(cases::other_keys_do_not_meet);
}

// Covers: behavior/cache.md#15
// Covers: behavior/cache.md#16
// Covers: behavior/cache.md#28
#[test]
fn cch_3_5_a_store_that_is_down_or_slow_is_a_miss_in_a_directory() {
    run(cases::a_store_that_is_down_or_slow_is_a_miss);
}

// Covers: behavior/cache.md#29
// Covers: behavior/cache.md#29a
// Covers: behavior/cache.md#29b
#[test]
fn cch_3_5a_a_store_that_is_down_is_left_alone_in_a_directory() {
    run(cases::a_store_that_is_down_is_left_alone);
}

// Covers: behavior/cache.md#19
// Covers: behavior/cache.md#32
#[test]
fn cch_5_4_one_replica_keeps_the_cap_in_a_directory() {
    run(cases::one_replica_keeps_the_cap);
}

// Covers: behavior/cache.md#46
#[test]
fn cch_5_4b_no_replica_believes_the_work_place_is_full_in_a_directory() {
    run(cases::no_replica_believes_the_work_place_is_full);
}
