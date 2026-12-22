//! The records of a kept request and the decryption of its sealed part (RCP-5.2a, RCP-6.7a,
//! AUD-5.2a, AUD-5.3): the start record a receipt names and the end record after it, read from
//! the durable place, and the sealed part opened with the key of its period, only with the master
//! key.

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use accipiter_audit::{AuditReading, GroupCommit, MasterKey, Sealing};
use accipiter_ports::{
    AuditEvent, AuditLink, AuditReadError, RecordPosition, RequestEnd, RequestHistory,
    SeededRandomness, Status,
};
use common::seals::Places;
use common::{Bench, Shared, Time, block_on, context, request_id, sealed_start, sealing, start};

fn bench() -> Bench {
    common::bench(GroupCommit::new(0, 256, 2_000).unwrap())
}

fn end(number: u16) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context: context(number),
        status: Status::Ok,
        result: None,
        timings_ms: BTreeMap::from([("execute".to_owned(), 5)]),
        warnings: Vec::new(),
    })
}

fn link(position: &RecordPosition) -> AuditLink {
    AuditLink {
        chain_id: position.chain_id.clone(),
        seq: position.seq,
        hash: position.hash.clone(),
    }
}

/// A reader of the durable place of `bench`, which decrypts with `sealing` if given.
fn reader(bench: &Bench, sealing: Option<Sealing>) -> AuditReading<Shared, Shared> {
    let places = Places::new();
    let durable = Shared(Arc::clone(&bench.store), Time(Arc::clone(&bench.time)));
    let reading = AuditReading::new(
        durable,
        places.seals_store(),
        Arc::new(common::reading::Alarms::default()),
    );
    match sealing {
        Some(sealing) => reading.with_sealing(sealing),
        None => reading,
    }
}

#[test]
fn rcp_5_2a_the_start_record_and_the_end_record_after_it_are_read() {
    let bench = bench();
    let position = block_on(bench.log.record(&sealed_start(1))).unwrap();
    block_on(bench.log.record(&start(2))).unwrap();
    block_on(bench.log.record(&end(1))).unwrap();
    let reading = reader(&bench, Some(sealing(3)));
    let id = request_id(1).to_string();
    let kept = block_on(reading.kept_request(&id, &link(&position)))
        .unwrap()
        .unwrap();
    assert_eq!(kept.start()["phase"], "start");
    assert_eq!(kept.start()["request_id"], id.as_str());
    assert!(kept.start().get("sealed").is_none(), "held apart");
    assert!(kept.sealed().is_some());
    let end = kept.end().unwrap();
    assert_eq!(end["phase"], "end");
    assert_eq!(end["request_id"], id.as_str());
    assert_eq!(end["timings_ms"]["execute"], 5);
}

#[test]
fn rcp_5_2a_a_start_record_the_link_does_not_name_is_not_kept() {
    let bench = bench();
    let position = block_on(bench.log.record(&sealed_start(1))).unwrap();
    let reading = reader(&bench, Some(sealing(3)));
    let mut other = link(&position);
    other.hash = format!("sha256:{}", "0".repeat(64));
    let id = request_id(1).to_string();
    assert_eq!(block_on(reading.kept_request(&id, &other)), Ok(None));
    let another = request_id(2).to_string();
    assert_eq!(
        block_on(reading.kept_request(&another, &link(&position))),
        Ok(None)
    );
    let kept = block_on(reading.kept_request(&id, &link(&position))).unwrap();
    assert!(
        kept.unwrap().end().is_none(),
        "a request without an end record"
    );
}

#[test]
fn aud_5_3_the_sealed_part_opens_with_the_master_key_only() {
    let bench = bench();
    let position = block_on(bench.log.record(&sealed_start(1))).unwrap();
    let id = request_id(1).to_string();
    let reading = reader(&bench, Some(sealing(3)));
    let kept = block_on(reading.kept_request(&id, &link(&position)))
        .unwrap()
        .unwrap();
    let content = block_on(reading.unseal(&kept)).unwrap();
    assert_eq!(
        content.request()["query"]["where"],
        "orders.zone = 'filter-value-south-4410'"
    );
    assert_eq!(content.security_context().subject, "company:u-123");
    assert_eq!(
        content.security_context().attributes["zone"],
        "attribute-value-north-7731"
    );
    let without = reader(&bench, None);
    assert_eq!(
        block_on(without.unseal(&kept)),
        Err(AuditReadError::Unavailable)
    );
    let other = Sealing::new(
        MasterKey::new([0x11; 32]),
        Arc::new(SeededRandomness::new(1)),
    );
    let wrong = reader(&bench, Some(other));
    assert_eq!(
        block_on(wrong.unseal(&kept)),
        Err(AuditReadError::Unavailable)
    );
}

#[test]
fn aud_5_2b_a_record_without_a_sealed_part_does_not_open() {
    let bench = bench();
    let position = block_on(bench.log.record(&start(1))).unwrap();
    let reading = reader(&bench, Some(sealing(3)));
    let id = request_id(1).to_string();
    let kept = block_on(reading.kept_request(&id, &link(&position)))
        .unwrap()
        .unwrap();
    assert_eq!(
        block_on(reading.unseal(&kept)),
        Err(AuditReadError::Internal)
    );
}
