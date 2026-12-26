//! The status of the replica through the core: what it gathers and its records (LIM-11.4a).

#![cfg(test)]

mod query_support;

use accipiter_core::{AdminReceived, ReplicaStatus, RequestKind, RequestPlace};
use accipiter_ports::{
    AuditEvent, CircuitStatus, Lane, LaneStatus, LimitsStatus, MemoryBudget, Status,
};
use query_support::{Harness, administrator};

/// The status, or the code that refuses it.
fn status(harness: &Harness) -> Result<ReplicaStatus, String> {
    let received = AdminReceived {
        request_id: harness.receive().request_id,
        action: "adminStatus",
        target: None,
    };
    let caller = administrator();
    let status = harness.path.replica_status(&received, &caller);
    let status = harness.runtime.block_on(status);
    status.map_err(|document| document.code.as_str().to_owned())
}

#[test]
fn lim_11_4a_the_status_is_that_of_the_limits_and_of_the_chain_of_its_own_record() {
    let harness = Harness::new();
    let limits = LimitsStatus {
        lanes: vec![LaneStatus {
            lane: Lane::new("agents".to_owned()),
            workers: 2,
            busy: 1,
            queued: 3,
            queue_length: 40,
            in_progress: 4,
        }],
        memory: MemoryBudget {
            declared_bytes: 9,
            budget_bytes: None,
        },
        circuit_breakers: vec![CircuitStatus {
            source: "gold".to_owned(),
            retry_after_seconds: Some(3),
        }],
    };
    *harness.limits.status.lock().unwrap() = limits.clone();
    let answered = status(&harness).unwrap();
    assert_eq!(answered.limits, limits);
    assert_eq!(answered.accipiter_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(answered.max_in_flight_requests, 2000);
    assert_ne!(answered.chain_id, "");
    let events = harness.audit.events();
    let [
        AuditEvent::AdminStart(start),
        AuditEvent::AdminEnd { action, status },
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!((start, &Status::Ok), (action, status));
    assert_eq!(start.action, "adminStatus");
}

#[test]
fn lim_11_4a_the_requests_in_progress_are_all_but_the_health_checks() {
    let harness = Harness::new();
    let in_progress = || status(&harness).unwrap().in_progress;
    assert_eq!(in_progress(), 0);
    let enter = |kind| harness.path.enter(kind).unwrap();
    let operation = enter(RequestKind::Operation);
    let places: Vec<RequestPlace> = [RequestKind::Other, RequestKind::Other, RequestKind::Health]
        .into_iter()
        .map(enter)
        .collect();
    assert_eq!(in_progress(), 3);
    // Changing its place for one of the lane `emergency` counts it neither twice nor never.
    let received = AdminReceived {
        request_id: harness.receive().request_id,
        action: "adminStatus",
        target: None,
    };
    let caller = administrator();
    let admitted = harness.path.admit_emergency(&received, &caller, &operation);
    assert!(harness.runtime.block_on(admitted).is_ok());
    assert_eq!(in_progress(), 3);
    drop(places);
    assert_eq!(in_progress(), 1);
    drop(operation);
    assert_eq!(in_progress(), 0);
}
