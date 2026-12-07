//! The audit log as a dependency of `/readyz`, asked in the background (API-9.2, AUD-1.2).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;

use accipiter_ports::ReadinessProbe;
use common::{block_on, new_log};

#[test]
fn api_9_2_the_audit_log_is_available_once_its_start_up_record_is_confirmed() {
    let (store, log) = new_log();
    store.down.store(true, Ordering::SeqCst);
    assert!(!block_on(log.is_available()), "no start-up record yet");
    store.down.store(false, Ordering::SeqCst);
    assert!(
        block_on(log.is_available()),
        "the start-up record is retried"
    );
    assert_eq!(store.stored().len(), 1, "only the start-up record");
    assert!(block_on(log.is_available()));
    assert_eq!(store.stored().len(), 1, "asking writes nothing more");
}

#[test]
fn api_9_2_the_audit_log_is_not_available_while_its_store_is_down() {
    let (store, log) = new_log();
    block_on(log.start()).unwrap();
    store.down.store(true, Ordering::SeqCst);
    assert!(!block_on(log.is_available()));
    store.down.store(false, Ordering::SeqCst);
    assert!(block_on(log.is_available()));
}
