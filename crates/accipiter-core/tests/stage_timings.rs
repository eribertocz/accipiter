//! The clear-text fields of the `request` records that the request path fills: the time of each
//! stage in the end record, and the filters the compiler gives (AUD-3.1, AUD-3.5, AUD-4.11).

#![cfg(test)]

mod query_support;

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_ports::{AskedFilter, AuditEvent, CompileFailure, FilterValue, Scope};
use query_support::{Harness, ORIGIN, end_outcome, header, query_body, request};

fn milliseconds(entries: &[(&str, u64)]) -> BTreeMap<String, u64> {
    entries
        .iter()
        .map(|(stage, value)| ((*stage).to_owned(), *value))
        .collect()
}

/// Each test implementation takes its own time, so that each stage has a duration of its own.
fn paced(harness: &Harness) {
    harness.limits.pace.set(Duration::from_millis(3));
    harness.models.1.set(Duration::from_millis(5));
    harness.compiler.pace.set(Duration::from_micros(7_900));
    harness.executor.pace.set(Duration::from_millis(11));
    harness.receipts.pace.set(Duration::from_millis(13));
}

fn end_timings(harness: &Harness) -> BTreeMap<String, u64> {
    end_outcome(&harness.audit.events())
        .unwrap()
        .timings_ms
        .clone()
}

#[test]
fn aud_3_1_the_end_record_carries_the_whole_milliseconds_of_each_stage_that_ran() {
    let harness = Harness::new();
    paced(&harness);
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    assert_eq!(
        end_timings(&harness),
        milliseconds(&[
            ("limit", 3),
            ("pin", 5),
            ("compile", 7),
            ("execute", 11),
            ("receipt", 13),
        ])
    );
}

#[test]
fn aud_3_1_the_first_two_stages_are_timed_when_the_core_runs_them() {
    let harness = Harness::new();
    let received = harness.receive();
    let caller = harness
        .runtime
        .block_on(harness.path.identify(&received, ORIGIN, header("valid")))
        .unwrap();
    harness
        .runtime
        .block_on(
            harness
                .path
                .require_scopes(&received, &caller, &[Scope::Query]),
        )
        .unwrap();
    let read = harness.path.read_request(&received, || {
        harness.clock.advance(Duration::from_millis(2));
        request(&query_body(""))
    });
    let stream = harness
        .runtime
        .block_on(harness.path.query(&received, &caller, &read))
        .unwrap();
    harness.runtime.block_on(query_support::drain(stream));
    harness.settle();
    let timings = end_timings(&harness);
    assert_eq!(timings.get("receive"), Some(&2));
    assert_eq!(timings.get("identify"), Some(&0));
    assert_eq!(timings.len(), 7, "{timings:?}");
}

#[test]
fn aud_3_1_a_rejection_carries_the_stages_that_started_the_failed_one_included() {
    let harness = Harness::new();
    paced(&harness);
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Internal);
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_err());
    assert_eq!(
        end_timings(&harness),
        milliseconds(&[("limit", 3), ("pin", 5), ("compile", 7)])
    );
}

#[test]
fn aud_3_1_a_rejection_at_identity_carries_its_stage() {
    let harness = Harness::new();
    let received = harness.receive();
    let refused =
        harness
            .runtime
            .block_on(harness.path.identify(&received, ORIGIN, header("forged")));
    assert!(refused.is_err());
    assert_eq!(end_timings(&harness), milliseconds(&[("identify", 0)]));
}

#[test]
fn aud_4_11_the_start_record_carries_the_filters_the_compiler_gives() {
    let harness = Harness::new();
    let filters = vec![AskedFilter {
        fields: vec!["SALES.REGION".to_owned()],
        operator: "=".to_owned(),
        values: vec![FilterValue::Masked],
        inlined: false,
    }];
    *harness.compiler.asked_filters.lock().unwrap() = Ok(filters.clone());
    let (_, outcome) = harness.run(&query_body(r#", "time_zone": "UTC""#));
    assert!(outcome.is_ok());
    let events = harness.audit.events();
    let asked = events
        .iter()
        .find_map(|event| match event {
            AuditEvent::RequestStart(start) => start.asked.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(asked.metrics, ["sales.n"]);
    assert_eq!(asked.filters, filters);
}

#[test]
fn aud_4_11_filters_that_cannot_be_read_refuse_the_request_before_its_start_record() {
    let harness = Harness::new();
    *harness.compiler.asked_filters.lock().unwrap() = Err(CompileFailure::Internal);
    let (_, outcome) = harness.run(&query_body(r#", "time_zone": "UTC""#));
    assert!(outcome.is_err());
    assert!(
        !harness
            .audit
            .events()
            .iter()
            .any(|event| matches!(event, AuditEvent::RequestStart(_)))
    );
}
