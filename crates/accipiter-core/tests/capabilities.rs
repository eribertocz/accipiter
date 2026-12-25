//! The capabilities through the core: the configuration in force and the functions of the caller,
//! without a model, a publication or data (DIS-7).

#![cfg(test)]

mod query_support;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::capabilities::Capabilities;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{DiscoverChecked, DiscoverFunction};
use accipiter_ports::{ActiveModelState, AuditEvent, Lane, PublicationState, Status};
use query_support::{BUSINESS_TIME_ZONE, Harness, identity};
use serde_json::json;

fn run(harness: &Harness, lane: &str) -> Result<Capabilities, Box<ErrorDocument>> {
    let request_id = harness.path.first_stages().start().unwrap();
    let function = DiscoverFunction::new("capabilities").without_model();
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
    let functions = vec!["query", "capabilities"];
    let answer = harness
        .path
        .capabilities(&received, &caller, functions, check);
    harness.runtime.block_on(answer)
}

#[test]
fn dis_7_1a_the_lane_and_the_limits_are_those_of_the_lane_of_the_request() {
    let harness = Harness::new();
    for (lane, rows) in [("screen", 1_000), ("external", 500)] {
        let document = serde_json::to_value(run(&harness, lane).unwrap()).unwrap();
        assert_eq!(document["lane"], lane);
        assert_eq!(document["limits"], json!({ "max_rows": rows }));
    }
}

#[test]
fn dis_7_1_the_capabilities_state_the_configuration_in_force_and_the_functions_sorted() {
    let harness = Harness::new();
    let document = serde_json::to_value(run(&harness, "external").unwrap()).unwrap();
    let contracts = document["contracts"].as_object().unwrap();
    assert_eq!(contracts["accipiter.capabilities"], "1.0.0");
    assert!(!contracts.contains_key("accipiter.job"));
    let expected = json!({
        "contract": "accipiter.capabilities",
        "contract_version": "1.0.0",
        "accipiter_version": env!("CARGO_PKG_VERSION"),
        "contracts": contracts,
        "menura_version": "1.6.2",
        "doors": ["api"],
        "functions": ["capabilities", "query"],
        "lane": "external",
        "limits": {"max_rows": 500},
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
