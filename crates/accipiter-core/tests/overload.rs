//! LIM-10 and LIM-2.7: the maximum of requests in progress, and the places of the functions of
//! the lane `emergency`.

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_core::{AdminReceived, ClientLimits, QueryPath, RequestKind, RequestPlace};
use accipiter_ports::{AuditEvent, LimitRejection, Status};
use query_support::*;

/// A replica that admits `maximum` requests in progress.
fn replica(maximum: u32) -> Harness {
    let mut harness = Harness::new();
    let limits = ClientLimits {
        max_in_flight_requests: maximum,
        ..ClientLimits::default()
    };
    harness.path = harness.path.with_client_limits(limits);
    harness
}

fn listing(harness: &Harness) -> AdminReceived {
    AdminReceived {
        request_id: harness.receive().request_id,
        action: "adminListModels",
        target: None,
    }
}

/// The code that refuses the lane `emergency` to one more administrator in `place`, if any.
fn refusal(harness: &Harness, place: &RequestPlace) -> Option<String> {
    let received = listing(harness);
    let caller = administrator();
    let admitted = harness.path.admit_emergency(&received, &caller, place);
    let refused = harness.runtime.block_on(admitted).err();
    refused.map(|document| document.code.as_str().to_owned())
}

/// The codes of the `admin` records of `harness`.
fn recorded(harness: &Harness) -> Vec<String> {
    let events = harness.audit.events();
    let codes = events.iter().filter_map(|event| match event {
        AuditEvent::AdminEnd {
            action,
            status: Status::Error { code },
        } if action.identity.is_some() => Some(code.clone().into_owned()),
        _ => None,
    });
    codes.collect()
}

#[test]
fn lim_10_1_a_request_over_the_maximum_has_no_place_until_another_ends() {
    let harness = replica(16);
    let mut places: Vec<RequestPlace> = (0..16)
        .filter_map(|_| harness.path.enter(RequestKind::Other))
        .collect();
    assert_eq!(places.len(), 16);
    assert!(harness.path.enter(RequestKind::Other).is_none());
    places.pop();
    let _again = harness.path.enter(RequestKind::Other).unwrap();
    assert!(harness.path.enter(RequestKind::Other).is_none());
}

#[test]
fn lim_10_1_the_answer_is_overloaded_with_a_retry_after_one_second() {
    let harness = Harness::new();
    let document = QueryPath::overloaded(harness.receive().request_id);
    assert_eq!(document.code.as_str(), "ACC_LIM_OVERLOADED");
    assert_eq!(document.retry_after_seconds, Some(1));
    assert_eq!(ClientLimits::default().max_in_flight_requests, 2000);
}

#[test]
fn lim_10_2_the_routes_of_the_emergency_lane_have_64_places_more() {
    let harness = replica(16);
    let _places: Vec<RequestPlace> = (0..16)
        .filter_map(|_| harness.path.enter(RequestKind::Other))
        .collect();
    let more: Vec<RequestPlace> = (0..70)
        .filter_map(|_| harness.path.enter(RequestKind::Operation))
        .collect();
    assert_eq!(more.len(), 64);
    let checks: Vec<RequestPlace> = (0..70)
        .filter_map(|_| harness.path.enter(RequestKind::Health))
        .collect();
    assert_eq!(checks.len(), 70, "a health check is never refused");
    assert!(harness.path.enter(RequestKind::Other).is_none());
}

#[test]
fn lim_2_7_sixty_four_emergency_functions_run_at_once_and_one_more_is_refused_and_recorded() {
    let harness = replica(16);
    let mut running = Vec::new();
    for _ in 0..64 {
        // Each gives its place back to the maximum of 16 once it has one of the lane.
        let place = harness.path.enter(RequestKind::Other).unwrap();
        assert_eq!(refusal(&harness, &place), None);
        running.push(place);
    }
    let one_more = harness.path.enter(RequestKind::Operation).unwrap();
    let overloaded = Some("ACC_LIM_OVERLOADED".to_owned());
    assert_eq!(refusal(&harness, &one_more), overloaded);
    assert_eq!(recorded(&harness), ["ACC_LIM_OVERLOADED"]);
    running.pop();
    assert_eq!(refusal(&harness, &one_more), None);
}

#[test]
fn lim_2_7_the_user_of_an_emergency_function_is_counted_until_its_answer_ends() {
    let harness = Harness::new();
    let place = harness.path.enter(RequestKind::Operation).unwrap();
    assert_eq!(refusal(&harness, &place), None);
    let released = || harness.limits.released.load(Ordering::SeqCst);
    assert_eq!(harness.limits.admitted.load(Ordering::SeqCst), 1);
    assert_eq!(released(), 0);
    drop(place);
    assert_eq!(released(), 1);
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 9,
    });
    let place = harness.path.enter(RequestKind::Operation).unwrap();
    assert_eq!(refusal(&harness, &place).as_deref(), Some("ACC_LIM_RATE"));
    assert_eq!(recorded(&harness), ["ACC_LIM_RATE"]);
}
