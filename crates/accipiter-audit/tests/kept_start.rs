//! The start record a receipt's `audit_link` names, read from the durable place (RCP-6.2a): kept
//! only when a `request` start record of the same request has that chain, sequence number and
//! hash; an expired record is not kept.

#![cfg(test)]

mod common;

use std::num::NonZeroU64;

use accipiter_ports::{AuditLink, AuditReader};
use common::block_on;
use common::raw::{RawChain, request_end, request_start};
use common::reading::{reader, rewrite};
use common::seals::Places;
use serde_json::json;

const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
const REQUEST_ONE: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0001";
const REQUEST_TWO: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0002";

/// A chain of four records, in groups of two: the start and end of request 1, a system record,
/// and the start of request 2.
fn chain(places: &Places) -> RawChain {
    let mut chain = RawChain::new(CHAIN);
    chain
        .push(
            "2026-11-28T10:00:00.000000Z",
            request_start(1, "ana", "api", &["sales"], &[]),
        )
        .push(
            "2026-11-28T10:00:01.000000Z",
            request_end(1, "ana", "api", "ok"),
        )
        .push(
            "2026-11-28T10:00:02.000000Z",
            json!({ "kind": "system", "asked": { "action": "startup" } }),
        )
        .push(
            "2026-11-28T10:00:03.000000Z",
            request_start(2, "ana", "api", &["sales"], &[]),
        );
    chain.write_groups(&places.durable, &[2]);
    chain
}

fn link(chain: &RawChain, seq: u64) -> AuditLink {
    let record = &chain.records[usize::try_from(seq - 1).unwrap()];
    AuditLink {
        chain_id: CHAIN.to_owned(),
        seq: NonZeroU64::new(seq).unwrap(),
        hash: record["hash"].as_str().unwrap().to_owned(),
    }
}

#[test]
fn rcp_6_2a_a_kept_start_record_of_the_same_request_is_found_in_any_group() {
    let places = Places::new();
    let chain = chain(&places);
    let (reading, _) = reader(&places);
    block_on(async {
        assert!(
            reading
                .is_kept_start(REQUEST_ONE, &link(&chain, 1))
                .await
                .unwrap()
        );
        assert!(
            reading
                .is_kept_start(REQUEST_TWO, &link(&chain, 4))
                .await
                .unwrap()
        );
    });
}

#[test]
fn rcp_6_2a_a_link_that_names_no_start_record_of_the_request_is_not_kept() {
    let places = Places::new();
    let chain = chain(&places);
    let (reading, _) = reader(&places);
    let mut other_hash = link(&chain, 1);
    other_hash.hash = link(&chain, 4).hash;
    let mut other_chain = link(&chain, 1);
    other_chain.chain_id = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a02".to_owned();
    let mut not_a_chain = link(&chain, 1);
    not_a_chain.chain_id = "../audit".to_owned();
    let mut beyond = link(&chain, 1);
    beyond.seq = NonZeroU64::new(9).unwrap();
    let cases = [
        (REQUEST_TWO, link(&chain, 1)),
        (REQUEST_ONE, link(&chain, 2)),
        (REQUEST_ONE, other_hash),
        (REQUEST_ONE, other_chain),
        (REQUEST_ONE, not_a_chain),
        (REQUEST_ONE, beyond),
    ];
    block_on(async {
        for (request_id, link) in &cases {
            assert!(
                !reading.is_kept_start(request_id, link).await.unwrap(),
                "{link:?}"
            );
        }
    });
}

#[test]
fn rcp_6_2a_an_expired_start_record_is_not_kept() {
    let places = Places::new();
    let chain = chain(&places);
    rewrite(&places.durable, CHAIN, |records| {
        records.retain(|record| record["seq"] != json!(1) && record["seq"] != json!(2));
    });
    let (reading, _) = reader(&places);
    block_on(async {
        assert!(
            !reading
                .is_kept_start(REQUEST_ONE, &link(&chain, 1))
                .await
                .unwrap()
        );
    });
}
