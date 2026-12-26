use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::Mutex;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    IssuerId, ObjectEntry, RequestOutcome, RequestState, StoredObject, Subject, UtcTimestamp,
    Version,
};

use super::*;
use crate::owner_digest::unkeyed;

/// A durable place in memory, whose versions count the writes of each object.
#[derive(Default)]
struct Memory(Mutex<BTreeMap<ObjectKey, (Vec<u8>, u64)>>);

fn version(number: u64) -> Version {
    Version::new(Some(number.to_string()), None)
}

impl ObjectStore for Memory {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let mut objects = self.0.lock().unwrap();
        let outcome = if objects.contains_key(key) {
            ConditionalWrite::Rejected
        } else {
            objects.insert(key.clone(), (bytes, 1));
            ConditionalWrite::Written(version(1))
        };
        ready(Ok(outcome))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let mut objects = self.0.lock().unwrap();
        let outcome = match objects.get_mut(key) {
            Some(object) if version(object.1) == *expected => {
                *object = (bytes, object.1 + 1);
                ConditionalWrite::Written(version(object.1))
            }
            _ => ConditionalWrite::Rejected,
        };
        ready(Ok(outcome))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let object = self
            .0
            .lock()
            .unwrap()
            .get(key)
            .map(|(bytes, number)| StoredObject {
                bytes: bytes.clone(),
                version: version(*number),
            });
        ready(Ok(object))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let entries = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
            .map(|(key, (bytes, _))| ObjectEntry {
                key: key.clone(),
                size: u64::try_from(bytes.len()).unwrap(),
            })
            .collect();
        ready(Ok(entries))
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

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
fn api_6_1_each_status_is_appended_and_the_last_is_read_back() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store, key());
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
    assert_eq!(store.0.lock().unwrap().len(), 2, "nothing is replaced");
}

#[test]
fn lim_11_2_a_queued_status_keeps_its_position() {
    let queued = RequestStatus {
        state: RequestState::Queued { position: 3 },
        ..running()
    };
    let bytes = format::status_bytes("k2:00", &queued).unwrap();
    let (_, read) = format::parse_status(&bytes, request_id()).unwrap();
    assert_eq!(read, queued);
}

#[test]
fn adm_8_3_a_queued_status_is_stored_as_running_with_its_position() {
    let queued = RequestStatus {
        state: RequestState::Queued { position: 3 },
        ..running()
    };
    let bytes = format::status_bytes("k2:00", &queued).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["status"], "running");
    assert_eq!(stored["queue_position"], 3);
    let bytes = format::status_bytes("k2:00", &running()).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(stored["status"], "running");
    assert!(stored["queue_position"].is_null());
}

#[test]
fn adm_8_3_a_status_stored_as_queued_is_still_read() {
    let read = |status: &str, position: serde_json::Value| {
        let content = serde_json::json!({
            "owner": "k2:00", "status": status, "queue_position": position,
            "error": null, "rows_sent": 0, "bytes_sent": 0, "ended_at": null,
        });
        let bytes = content.to_string().into_bytes();
        format::parse_status(&bytes, request_id()).map(|(_, status)| status.state)
    };
    let queued = Ok(RequestState::Queued { position: 3 });
    assert_eq!(read("queued", 3.into()), queued);
    assert_eq!(read("running", 3.into()), queued);
    assert_eq!(
        read("running", serde_json::Value::Null),
        Ok(RequestState::Running)
    );
    for status in ["queued", "running"] {
        assert_eq!(read(status, "3".into()), Err(StoreError::Unavailable));
    }
}

#[test]
fn api_6_1_another_reader_is_told_apart_and_the_owner_is_not_in_clear() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store, key());
    block_on(statuses.write(&owner("analyst-1"), &running())).unwrap();
    let found = block_on(statuses.read(request_id(), &owner("analyst-2"))).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
    let unknown = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
    assert_eq!(
        block_on(statuses.read(unknown, &owner("analyst-1"))),
        Ok(None)
    );
    let objects = store.0.lock().unwrap();
    let (key, (content, _)) = objects.iter().next().unwrap();
    let expected = format!("requests/{}/status/00000000000000000000", request_id());
    assert_eq!(key.as_str(), expected);
    let content = String::from_utf8(content.clone()).unwrap();
    assert!(!content.contains("analyst-1"), "{content}");
}

#[test]
fn api_6_2_the_first_cancellation_mark_is_kept() {
    let statuses = DurableRequestStatuses::new(Memory::default(), key());
    assert_eq!(block_on(statuses.cancellation_mark(request_id())), Ok(None));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Operator)).unwrap();
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    assert_eq!(
        block_on(statuses.cancellation_mark(request_id())),
        Ok(Some(CancelledBy::Operator))
    );
}

#[test]
fn ops_2_14b_a_status_with_a_keyed_owner_is_read_by_its_owner_only() {
    let store = Memory::default();
    let analyst = owner("analyst-1");
    let keyed = key().keyed(&analyst.issuer_id, &analyst.subject);
    let bytes = format::status_bytes(&keyed, &running()).unwrap();
    let status_key = key_of(request_id(), "status/00000000000000000000");
    store.0.lock().unwrap().insert(status_key, (bytes, 1));
    let statuses = DurableRequestStatuses::new(&store, key());
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Owner);
    let found = block_on(statuses.read(request_id(), &owner("analyst-2"))).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
}

#[test]
fn ops_2_14c_a_status_written_by_0_7_0_has_a_keyed_owner() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store, key());
    let analyst = owner("analyst-1");
    block_on(statuses.write(&analyst, &running())).unwrap();
    let objects = store.0.lock().unwrap();
    let (content, _) = objects.values().next().unwrap();
    let (stored, _) = format::parse_status(content, request_id()).unwrap();
    assert_eq!(stored, key().keyed(&analyst.issuer_id, &analyst.subject));
}

#[test]
fn ops_2_14c_a_status_of_0_6_0_with_an_unkeyed_owner_is_still_read() {
    let store = Memory::default();
    let analyst = owner("analyst-1");
    let digest = unkeyed(&analyst.issuer_id, &analyst.subject);
    let bytes = format::status_bytes(&digest, &running()).unwrap();
    let status_key = key_of(request_id(), "status/00000000000000000000");
    store.0.lock().unwrap().insert(status_key, (bytes, 1));
    let statuses = DurableRequestStatuses::new(&store, key());
    let found = block_on(statuses.read(request_id(), &analyst)).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Owner);
    let found = block_on(statuses.read(request_id(), &owner("analyst-2"))).unwrap();
    assert_eq!(found.unwrap().ownership, Ownership::Other);
}

/// The key of the object `name` of the request `request_id`.
fn key_of(request_id: RequestId, name: &str) -> ObjectKey {
    super::key(request_id, name).unwrap()
}

#[test]
fn adm_10_9_the_statuses_and_the_mark_have_their_form_and_changed_ones_have_not() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store, key());
    let analyst = owner("analyst-1");
    block_on(statuses.write(&analyst, &running())).unwrap();
    block_on(statuses.write(&analyst, &cancelled())).unwrap();
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    let objects = store.0.lock().unwrap();
    assert_eq!(objects.len(), 3);
    for (key, (content, _)) in objects.iter() {
        assert_eq!(request_form(key, content), ObjectForm::Valid, "{key}");
        assert_eq!(request_form(key, b"{}"), ObjectForm::Invalid, "{key}");
        let renamed = ObjectKey::new(&format!("{key}.part")).unwrap();
        assert_eq!(request_form(&renamed, content), ObjectForm::Invalid);
    }
    let other = ObjectKey::new("receipts/other").unwrap();
    assert_eq!(request_form(&other, b"{}"), ObjectForm::Undefined);
}

#[test]
fn adm_10_9_ops_2_14b_a_status_has_its_form_with_either_owner_digest() {
    let analyst = owner("analyst-1");
    let status_key = key_of(request_id(), "status/00000000000000000000");
    for digest in [
        unkeyed(&analyst.issuer_id, &analyst.subject),
        key().keyed(&analyst.issuer_id, &analyst.subject),
    ] {
        let bytes = format::status_bytes(&digest, &running()).unwrap();
        assert_eq!(
            request_form(&status_key, &bytes),
            ObjectForm::Valid,
            "{digest}"
        );
    }
    let bytes = format::status_bytes("k2:00", &running()).unwrap();
    assert_eq!(request_form(&status_key, &bytes), ObjectForm::Invalid);
}
