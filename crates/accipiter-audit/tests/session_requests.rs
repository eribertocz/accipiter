//! The requests of a session that its summary covers (RCP-6.8a): the start records of kind
//! `request` with the session and the user, read from the durable place.

#![cfg(test)]

mod common;

use std::sync::Arc;

use accipiter_audit::AuditReading;
use accipiter_contracts::RequestId;
use accipiter_ports::{AuditReader, RecordedUser, SessionRequests};
use common::block_on;
use common::raw::RawChain;
use common::reading::Alarms;
use common::seals::Places;
use serde_json::{Value, json};

const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
const OTHER_CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a09";
const SESSION: &str = "0193a1b0-1111-7222-8333-444455556666";
const FIRST: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b01";
const SECOND: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b02";

fn record(phase: &str, request_id: &str, session: &str, subject: &str) -> Value {
    json!({
        "kind": "request",
        "phase": phase,
        "request_id": request_id,
        "session_id": session,
        "identity": { "issuer_id": "corporate", "subject": subject },
    })
}

/// Start and end records of the session for `u-1`, a start record of the session for `u-2`, a
/// start record of another session for `u-1`, and, in another chain, a start record of the
/// session for `u-1`.
fn write_chains(places: &Places) {
    let mut chain = RawChain::new(CHAIN);
    chain.push(
        "2026-11-28T10:00:00.000000Z",
        record("start", SECOND, SESSION, "u-1"),
    );
    chain.push(
        "2026-11-28T10:00:01.000000Z",
        record("end", SECOND, SESSION, "u-1"),
    );
    let other_user = record(
        "start",
        "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b03",
        SESSION,
        "u-2",
    );
    chain.push("2026-11-28T10:00:02.000000Z", other_user);
    let other_session = record(
        "start",
        "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b04",
        "0193a1b0-1111-7222-8333-444455556667",
        "u-1",
    );
    chain.push("2026-11-28T10:00:03.000000Z", other_session);
    chain.write_groups(&places.durable, &[4]);
    let mut other = RawChain::new(OTHER_CHAIN);
    other.push(
        "2026-11-28T09:00:00.000000Z",
        record("start", FIRST, SESSION, "u-1"),
    );
    other.write_groups(&places.durable, &[1]);
}

#[test]
fn rcp_6_8a_only_the_start_records_of_the_session_and_the_user_are_listed() {
    let places = Places::new();
    write_chains(&places);
    let reading = AuditReading::new(
        places.durable_store(),
        places.seals_store(),
        Arc::new(Alarms::default()) as _,
    );
    let requests = SessionRequests {
        session_id: SESSION.to_owned(),
        user: RecordedUser {
            issuer_id: "corporate".to_owned(),
            subject: "u-1".to_owned(),
        },
    };
    let listed = block_on(reading.session_requests(&requests)).unwrap();
    let expected: Vec<RequestId> = [FIRST, SECOND]
        .iter()
        .map(|id| RequestId::parse(id).unwrap())
        .collect();
    assert_eq!(listed, expected);
}
