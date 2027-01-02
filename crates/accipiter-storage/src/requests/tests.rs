use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{IssuerId, RequestOutcome, RequestState, Subject};

use super::*;
use crate::test_store::{Kept, Memory, block_on};

fn owner(subject: &str) -> RequestOwner {
    RequestOwner {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
    }
}

/// The owner digest key of the tests (OPS-2.14a).
fn key() -> OwnerDigestKey {
    OwnerDigestKey::new(&[3; 32])
}

fn request_id() -> RequestId {
    RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap()
}

fn running() -> RequestStatus {
    RequestStatus {
        request_id: request_id(),
        state: RequestState::Running,
        rows_sent: 0,
        bytes_sent: 0,
    }
}

fn cancelled() -> RequestStatus {
    let document = AccipiterError::new(ErrorCode::RecCancelled, request_id())
        .document()
        .unwrap();
    RequestStatus {
        request_id: request_id(),
        state: RequestState::Ended {
            outcome: RequestOutcome::Cancelled(Box::new(document)),
            at: UtcTimestamp::from_unix_nanoseconds(1_800_000_000_123_456_789),
        },
        rows_sent: 3,
        bytes_sent: 24,
    }
}

#[test]
fn api_6_1_each_status_replaces_the_one_before_and_is_read_back() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    let analyst = owner("analyst-1");
    block_on(statuses.write(&analyst, &running())).unwrap();
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(
        found,
        Some(FoundStatus {
            status: running(),
            ownership: Ownership::Owner
        })
    );
    block_on(statuses.write(&analyst, &cancelled())).unwrap();
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(found.unwrap().status, cancelled());
    assert_eq!(store.0.lock().unwrap().len(), 1, "the status is replaced");
}

// Covers: behavior/admin/operations.md#6
#[test]
fn adm_8_3_api_6_1_a_request_that_waits_is_stored_as_queued_with_its_position() {
    let queued = RequestStatus {
        state: RequestState::Queued { position: 3 },
        ..running()
    };
    let bytes = format::status_bytes("k2:00", &queued).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["status"], "queued");
    assert_eq!(stored["queue_position"], 3);
    let (_, read) = format::parse_status(&bytes, request_id()).unwrap();
    assert_eq!(read, queued);
    let bytes = format::status_bytes("k2:00", &running()).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["status"], "running");
    assert!(stored["queue_position"].is_null());
}

#[test]
fn api_6_1_a_queued_status_without_a_number_as_its_position_is_not_read() {
    for position in [serde_json::Value::Null, "3".into()] {
        let content = serde_json::json!({
            "owner": "k2:00", "status": "queued", "queue_position": position,
            "error": null, "rows_sent": 0, "bytes_sent": 0, "ended_at": null,
        });
        let bytes = content.to_string().into_bytes();
        let read = format::parse_status(&bytes, request_id());
        assert_eq!(read, Err(StoreError::Unavailable));
    }
}

#[test]
fn api_6_1_another_reader_is_told_apart_and_the_owner_is_not_in_clear() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    block_on(statuses.write(&owner("analyst-1"), &running())).unwrap();
    let found = block_on(statuses.read(request_id(), &owner("analyst-2"))).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
    let unknown = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
    assert_eq!(
        block_on(statuses.read(unknown, &owner("analyst-1"))),
        Ok(None)
    );
    let objects = store.0.lock().unwrap();
    let (key, Kept { bytes: content, .. }) = objects.iter().next().unwrap();
    let expected = format!("requests/{}/status", request_id());
    assert_eq!(key.as_str(), expected);
    let content = String::from_utf8(content.clone()).unwrap();
    assert!(!content.contains("analyst-1"), "{content}");
}

#[test]
fn api_6_2_the_first_cancellation_mark_is_kept() {
    let statuses = WorkRequestStatuses::new(Memory::default(), key());
    assert_eq!(block_on(statuses.cancellation_mark(request_id())), Ok(None));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Operator)).unwrap();
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    assert_eq!(
        block_on(statuses.cancellation_mark(request_id())),
        Ok(Some(CancelledBy::Operator))
    );
}

#[test]
fn ops_2_14b_a_status_is_read_by_its_owner_only() {
    let store = Memory::default();
    let analyst = owner("analyst-1");
    let digest = key().digest(&analyst.issuer_id, &analyst.subject);
    let bytes = format::status_bytes(&digest, &running()).unwrap();
    let status_key = key_of(request_id(), "status");
    block_on(store.create(&status_key, bytes)).unwrap();
    let statuses = WorkRequestStatuses::new(&store, key());
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Owner);
    let found = block_on(statuses.read(request_id(), &owner("analyst-2"))).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
}

#[test]
fn ops_2_14c_a_status_is_written_with_the_digest_of_its_owner() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    let analyst = owner("analyst-1");
    block_on(statuses.write(&analyst, &running())).unwrap();
    let objects = store.0.lock().unwrap();
    let content = &objects.values().next().unwrap().bytes;
    let (stored, _) = format::parse_status(content, request_id()).unwrap();
    assert_eq!(stored, key().digest(&analyst.issuer_id, &analyst.subject));
}

#[test]
fn ops_2_14b_a_status_whose_owner_has_no_prefix_belongs_to_nobody() {
    let store = Memory::default();
    let analyst = owner("analyst-1");
    let digest = key().digest(&analyst.issuer_id, &analyst.subject);
    let bytes = format::status_bytes(digest.strip_prefix("k1:").unwrap(), &running()).unwrap();
    let status_key = key_of(request_id(), "status");
    block_on(store.create(&status_key, bytes)).unwrap();
    let statuses = WorkRequestStatuses::new(&store, key());
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
}

/// The key of the object `name` of the request `request_id`.
fn key_of(request_id: RequestId, name: &str) -> ObjectKey {
    super::key(request_id, name).unwrap()
}

/// The instant `seconds` after the epoch.
fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

/// `cancelled`, ended at `ended`.
fn ended(ended: UtcTimestamp) -> RequestStatus {
    let mut status = cancelled();
    if let RequestState::Ended { at, .. } = &mut status.state {
        *at = ended;
    }
    status
}

#[test]
fn api_6_4_ops_2_5_the_pass_removes_a_status_and_its_mark_past_their_time() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    store.at(at(1_000));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    block_on(statuses.write(&owner("analyst-1"), &ended(at(1_000)))).unwrap();
    let pass = |now| block_on(statuses.remove_expired(at(now), Duration::from_mins(15))).unwrap();
    pass(1_899);
    assert_eq!(store.0.lock().unwrap().len(), 2);
    pass(1_900);
    assert_eq!(store.0.lock().unwrap().len(), 0);
}

#[test]
fn api_6_4_the_pass_keeps_a_request_in_progress_and_removes_one_left_behind() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    store.at(at(1_000));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    block_on(statuses.write(&owner("analyst-1"), &running())).unwrap();
    let pass = |now| block_on(statuses.remove_expired(at(now), Duration::from_mins(15))).unwrap();
    pass(80_000);
    assert_eq!(store.0.lock().unwrap().len(), 2);
    pass(1_000 + 900 + 86_400);
    assert_eq!(store.0.lock().unwrap().len(), 0);
}

#[test]
fn api_6_4_the_pass_removes_a_mark_without_a_status_and_a_status_of_another_form() {
    let store = Memory::default();
    let statuses = WorkRequestStatuses::new(&store, key());
    store.at(at(1_000));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    let pass = || block_on(statuses.remove_expired(at(2_000), Duration::from_mins(15))).unwrap();
    pass();
    assert_eq!(store.0.lock().unwrap().len(), 0);
    block_on(store.create(&key_of(request_id(), "status"), b"{}".to_vec())).unwrap();
    pass();
    assert_eq!(store.0.lock().unwrap().len(), 0);
}
