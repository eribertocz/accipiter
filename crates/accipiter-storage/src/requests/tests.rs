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
    let statuses = DurableRequestStatuses::new(&store);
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
fn api_6_1_another_reader_is_told_apart_and_the_owner_is_not_in_clear() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store);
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
    let statuses = DurableRequestStatuses::new(Memory::default());
    assert_eq!(block_on(statuses.cancellation_mark(request_id())), Ok(None));
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Operator)).unwrap();
    block_on(statuses.mark_cancelled(request_id(), CancelledBy::Client)).unwrap();
    assert_eq!(
        block_on(statuses.cancellation_mark(request_id())),
        Ok(Some(CancelledBy::Operator))
    );
}

#[test]
fn adm_10_9_the_statuses_and_the_mark_have_their_form_and_changed_ones_have_not() {
    let store = Memory::default();
    let statuses = DurableRequestStatuses::new(&store);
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
