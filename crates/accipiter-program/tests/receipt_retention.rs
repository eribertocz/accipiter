//! The signed user-level receipt of a request is kept in the durable store as long as the audit
//! log of its day (RCP-5.1), from the real API door of a replica (see `isolation_support`) to the
//! expiry of the audit log over the same local places. Its deletion with that day is RCP-5.1a.

#![cfg(test)]

mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::Arc;

use accipiter_audit::{AuditMonitor, Expiry, ExpirySeals, MasterKey, SealKey, Sealing};
use accipiter_contracts::RequestId;
use accipiter_ports::{KeptReceipts, SystemRandomness, TestClock, UtcTimestamp, parse_instant};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::{PlaceKind, Places, open_place_copy};
use accipiter_storage::receipts::DurableReceipts;
use isolation_support::exchanges::Call;
use isolation_support::patient_audit::patient_audit;
use isolation_support::{Replica, question};
use serde_json::Value;
use session_pin_support::block_on;

/// The days the audit log is kept in this test.
const RETENTION_DAYS: u32 = 3;

/// One UTC day, in nanoseconds.
const DAY: i128 = 86_400_000_000_000;

struct Quiet;

impl AuditMonitor for Quiet {
    fn integrity_broken(&self) {}
    fn expiry_failed(&self) {}
    fn expiry_recovered(&self) {}
}

/// The receipt of `request_id` that a new store opened on the durable place under `root` reads.
fn kept_receipt(root: &Path, request_id: RequestId) -> Option<String> {
    let place = block_on(open_place_copy(PlaceKind::Durable, &root.join("durable"))).unwrap();
    let receipts = DurableReceipts::new(place, OwnerDigestKey::new(&[0x4f; 32]));
    let found = block_on(receipts.find_any(request_id)).unwrap();
    found.map(|receipt| receipt.as_str().to_owned())
}

/// The `request` start records of `request_id` in the audit log under `root`. Each object is a
/// group, the array of its records (AUD-6.5).
fn start_records(root: &Path, request_id: RequestId) -> Vec<Value> {
    let mut found = Vec::new();
    for chain in std::fs::read_dir(root.join("durable/audit")).unwrap() {
        for group in std::fs::read_dir(chain.unwrap().path()).unwrap() {
            let bytes = std::fs::read(group.unwrap().path()).unwrap();
            found.extend(serde_json::from_slice::<Vec<Value>>(&bytes).unwrap());
        }
    }
    found.retain(|record| {
        record["kind"] == "request"
            && record["phase"] == "start"
            && record["request_id"] == request_id.to_string()
    });
    found
}

/// The seal signing key of the replica, an invented Ed25519 key in PKCS#8 v1 DER (RFC 8410).
fn seal_key() -> SealKey {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([9; 32]);
    SealKey::from_pkcs8(&document).unwrap()
}

/// The days that one check of the expiry of the audit log removes at `now` (AUD-9.7).
fn expire_at(places: &'static Places, now: i128) -> usize {
    let clock = || TestClock::new(UtcTimestamp::from_unix_nanoseconds(now));
    let sealing = Sealing::new(
        MasterKey::new([0x5a; 32]),
        Arc::new(SystemRandomness::new()),
    );
    let audit = Arc::new(patient_audit(places.durable(), clock(), sealing));
    block_on(audit.start()).unwrap();
    let expiry = Expiry::new(
        places.durable_expiry().unwrap(),
        ExpirySeals {
            place: places.seals(),
            key: seal_key(),
        },
        clock(),
        Arc::clone(&audit) as _,
        audit.chain_id().to_string(),
        NonZeroU32::new(RETENTION_DAYS).unwrap(),
        Arc::new(Quiet),
    );
    block_on(expiry.check()).unwrap().removed.len()
}

#[test]
fn rcp_5_1_the_signed_receipt_is_kept_in_the_durable_store_as_long_as_the_audit_log_of_its_day() {
    for format in ["json", "arrow"] {
        kept_as_long_as_its_day(format);
    }
}

/// The rule for the receipt of one request whose result is in `format`.
fn kept_as_long_as_its_day(format: &str) {
    let Some(replica) = Replica::start(&format!("receipt-retention-{format}")) else {
        return;
    };
    let token = Some(replica.profiles[0].token.as_str());
    let body = question("total_amount", format, "");
    let answer = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let requested = answer.header("accipiter-request-id").unwrap();
    let request_id = RequestId::parse(requested).unwrap();
    let path = format!("/v1/receipts/{requested}");
    let delivered = replica.send(&Call::new("GET", &path, token));
    assert_eq!(delivered.status, 200, "{}", delivered.text());
    let signed = Some(delivered.text());
    assert_eq!(kept_receipt(&replica.root, request_id), signed, "{format}");
    if format == "json" {
        assert_eq!(answer.json()["receipt"].as_str(), signed.as_deref());
    }

    let starts = start_records(&replica.root, request_id);
    let recorded = parse_instant(starts[0]["time"].as_str().unwrap()).unwrap();
    let day = recorded.unix_nanoseconds().div_euclid(DAY);
    let first_expired = (day + i128::from(RETENTION_DAYS) + 1) * DAY;
    assert_eq!(expire_at(replica.places, first_expired - 1), 0);
    assert_eq!(start_records(&replica.root, request_id), starts);
    assert_eq!(
        kept_receipt(&replica.root, request_id),
        signed,
        "the last instant of the last day that the audit log is kept"
    );

    assert!(expire_at(replica.places, first_expired) > 0);
    assert_eq!(
        start_records(&replica.root, request_id),
        Vec::<Value>::new()
    );
    assert_eq!(kept_receipt(&replica.root, request_id), None);
}
