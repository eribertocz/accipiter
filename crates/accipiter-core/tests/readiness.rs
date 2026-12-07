//! The readiness of the replica: a background check of its dependencies every 5 seconds of the
//! injected clock, which `/readyz` reads without calling a dependency (API-9.2, API-9.2a).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_core::READINESS_INTERVAL;
use accipiter_ports::{ActiveModelState, PublicationState};
use query_support::Harness;

fn asked(harness: &Harness) -> Vec<usize> {
    harness
        .probes
        .iter()
        .map(|probe| probe.asked.load(Ordering::SeqCst))
        .collect()
}

#[test]
fn api_9_2_not_ready_before_the_first_check_and_ready_when_every_dependency_is() {
    let harness = Harness::new();
    assert!(!harness.path.is_ready());
    harness.runtime.block_on(harness.path.check_readiness());
    assert!(harness.path.is_ready());
    assert_eq!(asked(&harness), [1, 1, 1, 1]);
}

#[test]
fn api_9_2_the_loss_of_any_dependency_makes_the_replica_not_ready() {
    for lost in 0..4 {
        let harness = Harness::new();
        harness.runtime.block_on(harness.path.check_readiness());
        assert!(harness.path.is_ready());
        harness.probes[lost]
            .available
            .store(false, Ordering::SeqCst);
        harness.clock.advance(READINESS_INTERVAL);
        harness.runtime.block_on(harness.path.check_readiness());
        assert!(!harness.path.is_ready(), "dependency {lost}");
        harness.probes[lost].available.store(true, Ordering::SeqCst);
        harness.clock.advance(READINESS_INTERVAL);
        harness.runtime.block_on(harness.path.check_readiness());
        assert!(harness.path.is_ready(), "dependency {lost} is back");
    }
}

#[test]
fn api_9_2_the_dependencies_are_checked_every_5_seconds_of_the_injected_clock() {
    assert_eq!(READINESS_INTERVAL, Duration::from_secs(5));
    let harness = Harness::new();
    harness.runtime.block_on(harness.path.check_readiness());
    harness.probes[0].available.store(false, Ordering::SeqCst);
    harness.clock.advance(Duration::from_millis(4_999));
    harness.runtime.block_on(harness.path.check_readiness());
    assert_eq!(asked(&harness), [1, 1, 1, 1]);
    assert!(harness.path.is_ready(), "the answer of the last check");
    harness.clock.advance(Duration::from_millis(1));
    harness.runtime.block_on(harness.path.check_readiness());
    assert_eq!(asked(&harness), [2, 2, 2, 2]);
    assert!(!harness.path.is_ready());
}

#[test]
fn api_9_2_reading_readiness_never_calls_a_dependency() {
    let harness = Harness::new();
    harness.runtime.block_on(harness.path.check_readiness());
    for _ in 0..100 {
        assert!(harness.path.is_ready());
    }
    assert_eq!(asked(&harness), [1, 1, 1, 1]);
}

#[test]
fn api_9_2_the_background_watch_checks_without_being_asked() {
    let Harness { path, runtime, .. } = Harness::new();
    let path = std::sync::Arc::new(path);
    let ready = runtime.block_on(async {
        let _watch = path.watch_readiness();
        for _ in 0..200 {
            if path.is_ready() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        false
    });
    assert!(ready);
}

#[test]
fn api_9_2a_no_active_model_and_no_publication_do_not_fail_readiness() {
    let harness = Harness::with_publication(PublicationState::None);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    harness.runtime.block_on(harness.path.check_readiness());
    assert!(harness.path.is_ready());
}
