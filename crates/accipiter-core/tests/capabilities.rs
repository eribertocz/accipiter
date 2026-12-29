//! The capabilities through the core: the configuration in force and the functions of the caller,
//! without a model, a publication or data (DIS-7).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::common::{Door, ResultFormat};
use accipiter_contracts::documents::capabilities::Capabilities;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{DiscoverChecked, DiscoverFunction, OfferedFunctions};
use accipiter_ports::{
    ActiveModelState, AuditEvent, Lane, LimitRejection, PublicationState, Status,
};
use query_support::{BUSINESS_TIME_ZONE, Harness, identity};
use serde_json::json;

fn run(harness: &Harness, lane: &str) -> Result<Capabilities, Box<ErrorDocument>> {
    let request_id = harness.path.first_stages().start().unwrap();
    let function = DiscoverFunction::new("capabilities")
        .without_model()
        .without_quota();
    let received = harness
        .path
        .received_discover(request_id, Door::Api, function);
    let mut caller = identity();
    caller.scopes.clear();
    caller.lane = Lane::new(lane.to_owned());
    let check = || {
        Ok(DiscoverChecked {
            ticket: None,
            request: (),
        })
    };
    let offered = OfferedFunctions {
        functions: vec!["query", "capabilities"],
        result_formats: vec![ResultFormat::Arrow, ResultFormat::Json],
    };
    let answer = harness
        .path
        .capabilities(&received, &caller, offered, check);
    harness.runtime.block_on(answer)
}

#[test]
fn dis_7_1a_the_lane_and_the_limits_are_those_of_the_lane_of_the_request() {
    let harness = Harness::new();
    for (lane, rows, quota) in [("screen", 1_000, None), ("external", 500, Some(1_800))] {
        let document = serde_json::to_value(run(&harness, lane).unwrap()).unwrap();
        assert_eq!(document["lane"], lane);
        let limits = json!({
            "max_rows": rows,
            "requests_per_minute": 60,
            "concurrent_requests": 4,
            "daily_quota_seconds": quota,
        });
        assert_eq!(document["limits"], limits);
    }
}

#[test]
fn dis_7_1_the_capabilities_state_the_configuration_in_force_and_the_functions_sorted() {
    let harness = Harness::new();
    let document = serde_json::to_value(run(&harness, "external").unwrap()).unwrap();
    let contracts = document["contracts"].as_object().unwrap();
    assert_eq!(contracts["accipiter.capabilities"], "1.1.0");
    assert!(!contracts.contains_key("accipiter.job"));
    let expected = json!({
        "contract": "accipiter.capabilities",
        "contract_version": "1.1.0",
        "accipiter_version": env!("CARGO_PKG_VERSION"),
        "contracts": contracts,
        "menura_version": "1.6.2",
        "doors": ["api"],
        "functions": ["capabilities", "query"],
        "lane": "external",
        "limits": {
            "max_rows": 500,
            "requests_per_minute": 60,
            "concurrent_requests": 4,
            "daily_quota_seconds": 1_800,
        },
        "usage": {
            "requests_last_minute": 3,
            "concurrent_requests": 1,
            "quota_seconds_used": 900,
        },
        "result_formats": ["arrow", "json"],
        "business_time_zone": BUSINESS_TIME_ZONE,
        "client_time_zone_allowed": true,
        "max_session_seconds": 3_600,
    });
    assert_eq!(document, expected);
    let events = harness.audit.events();
    let [AuditEvent::DiscoverEnd(end)] = events.as_slice() else {
        panic!("one end record, not {events:?}");
    };
    assert_eq!((end.action, &end.status), ("capabilities", &Status::Ok));
}

// Covers: behavior/limits/lanes-and-fairness.md#31
#[test]
fn lim_11_1_without_a_quota_the_capabilities_state_it_as_null() {
    let document = serde_json::to_value(run(&Harness::new(), "screen").unwrap()).unwrap();
    let usage = json!({
        "requests_last_minute": 3,
        "concurrent_requests": 1,
        "quota_seconds_used": null,
    });
    assert_eq!(document["usage"], usage);
}

// Covers: behavior/limits/basic.md#16
#[test]
fn lim_4_4_the_capabilities_answer_with_the_quota_spent_and_free_their_slot() {
    let harness = Harness::new();
    *harness.limits.quota_refusal.lock().unwrap() = Some(LimitRejection::Quota {
        retry_after_seconds: 7,
    });
    let answered = serde_json::to_value(run(&harness, "external").unwrap()).unwrap();
    assert_eq!(answered["usage"]["quota_seconds_used"], 900);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn lim_4_4_the_other_limits_still_refuse_the_capabilities() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 7,
    });
    let refused = run(&harness, "screen").unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_LIM_RATE");
}

#[test]
fn dis_1_8_the_capabilities_need_neither_a_model_nor_a_publication() {
    let harness = Harness::with_publication(PublicationState::None);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    assert!(run(&harness, "screen").is_ok());
}

#[test]
fn dis_7_1a_a_lane_that_does_not_exist_is_an_unexpected_failure() {
    let refused = run(&Harness::new(), "none").unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_INTERNAL");
}
