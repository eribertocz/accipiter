use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::Mutex;

use accipiter_ports::{IssuerId, ObjectEntry, StoredObject, Subject, Version};

use super::*;

/// A durable place in memory.
#[derive(Default)]
struct Memory(Mutex<BTreeMap<ObjectKey, Vec<u8>>>);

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
            objects.insert(key.clone(), bytes);
            ConditionalWrite::Written(Version::new(None, None))
        };
        ready(Ok(outcome))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Err(StoreError::Unavailable))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let object = self.0.lock().unwrap().get(key).map(|bytes| StoredObject {
            bytes: bytes.clone(),
            version: Version::new(None, None),
        });
        ready(Ok(object))
    }

    fn list(
        &self,
        _prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(Ok(Vec::new()))
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn owner(issuer: &str, subject: &str) -> ReceiptOwner {
    ReceiptOwner {
        issuer_id: IssuerId::new(issuer.to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
    }
}

fn request_id() -> RequestId {
    RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap()
}

fn receipt() -> SignedReceipt {
    SignedReceipt::try_from("header.payload.signature".to_owned()).unwrap()
}

#[test]
fn api_4_2_the_owner_reads_the_kept_receipt() {
    let receipts = DurableReceipts::new(Memory::default());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let found = block_on(receipts.find(request_id(), &analyst)).unwrap();
    assert_eq!(found, Some(receipt()));
}

#[test]
fn err_1_7_another_identity_and_an_unknown_request_find_the_same_nothing() {
    let receipts = DurableReceipts::new(Memory::default());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let other_subject = owner("company", "analyst-2");
    let other_issuer = owner("partner", "analyst-1");
    let unknown = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
    assert_eq!(
        block_on(receipts.find(request_id(), &other_subject)),
        Ok(None)
    );
    assert_eq!(
        block_on(receipts.find(request_id(), &other_issuer)),
        Ok(None)
    );
    assert_eq!(block_on(receipts.find(unknown, &analyst)), Ok(None));
}

#[test]
fn api_4_2_a_receipt_is_kept_once_and_its_owner_is_not_in_clear() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store);
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let again = block_on(receipts.keep(request_id(), &analyst, &receipt()));
    assert_eq!(again, Err(StoreError::Unavailable));
    let objects = store.0.lock().unwrap();
    let (key, content) = objects.iter().next().unwrap();
    assert_eq!(key.as_str(), format!("receipts/{}", request_id()));
    let content = String::from_utf8(content.clone()).unwrap();
    assert!(!content.contains("analyst-1"), "{content}");
    assert!(content.ends_with("header.payload.signature\n"));
}

#[test]
fn adm_10_9_a_kept_receipt_has_its_form_and_a_changed_one_has_not() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store);
    block_on(receipts.keep(request_id(), &owner("company", "a"), &receipt())).unwrap();
    let objects = store.0.lock().unwrap();
    let (key, content) = objects.iter().next().unwrap();
    assert_eq!(kept_receipt_form(key, content), ObjectForm::Valid);
    assert_eq!(kept_receipt_form(key, &content[1..]), ObjectForm::Invalid);
    let renamed = ObjectKey::new("receipts/other").unwrap();
    assert_eq!(kept_receipt_form(&renamed, content), ObjectForm::Invalid);
    let other = ObjectKey::new("receipt-keys/other").unwrap();
    assert_eq!(kept_receipt_form(&other, content), ObjectForm::Undefined);
}

#[test]
fn rcp_6_4a_an_auditor_finds_a_receipt_whoever_made_it() {
    let receipts = DurableReceipts::new(Memory::default());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    assert_eq!(
        block_on(receipts.find_any(request_id())),
        Ok(Some(receipt()))
    );
    let unknown = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
    assert_eq!(block_on(receipts.find_any(unknown)), Ok(None));
}
