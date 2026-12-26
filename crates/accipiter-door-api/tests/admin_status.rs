//! `GET /v1/admin/status` over HTTP (LIM-11.4a), with test limits and a test audit log behind the
//! core.

#![cfg(test)]

mod common;

use accipiter_core::Scope;
use accipiter_core::interfaces::{AuditEvent, Status};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const STATUS: &str = "/v1/admin/status";

fn ask(door: &Harness, token: &str) -> Reply {
    let authorization = bearer(token);
    door.get(STATUS, &[("authorization", &authorization)])
}

/// The actions of the `admin` records, with the status of an end record.
fn records(door: &Harness) -> Vec<(String, Option<Status>)> {
    let events = door.data.audit.events().into_iter();
    let records = events.filter_map(|event| match event {
        AuditEvent::AdminStart(action) => Some((action.action, None)),
        AuditEvent::AdminEnd { action, status } => Some((action.action, Some(status))),
        _ => None,
    });
    records.collect()
}

#[test]
fn lim_11_4a_the_status_has_the_members_of_the_contract() {
    let door = Harness::start(Mode::Direct);
    let reply = ask(&door, OPERATE_TOKEN);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let document: Value = serde_json::from_slice(&reply.body).unwrap();
    let expected = json!({
        "accipiter_version": env!("CARGO_PKG_VERSION"),
        "chain_id": "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b",
        "lanes": [{"lane": "screen", "workers": 6, "busy": 6, "queued": 2, "queue_length": 60,
                   "in_progress": 8}],
        "main_process": {"in_progress": 1, "max_in_flight_requests": 2000},
        "memory": {"declared_bytes": 32_212_254_720_u64, "budget_bytes": 51_539_607_552_u64},
        "circuit_breakers": [
            {"source": "gold", "open": false, "retry_after_seconds": null},
            {"source": "silver", "open": true, "retry_after_seconds": 7},
        ],
    });
    assert_eq!(document, expected);
    let action = || "adminStatus".to_owned();
    assert_eq!(
        records(&door),
        [(action(), None), (action(), Some(Status::Ok))]
    );
}

// Covers: behavior/limits/lanes-and-fairness.md#30
#[test]
fn lim_11_4_the_status_requires_the_operate_scope() {
    let door = Harness::start(Mode::Direct);
    let others = token_with(&[Scope::Query, Scope::Admin, Scope::Audit]);
    for token in [others.as_str(), NO_SCOPE_TOKEN] {
        let reply = ask(&door, token);
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    }
    let refused = Status::Error {
        code: "ACC_IDN_SCOPE_INSUFFICIENT".into(),
    };
    let one = ("adminStatus".to_owned(), Some(refused));
    assert_eq!(records(&door), [one.clone(), one]);
}
