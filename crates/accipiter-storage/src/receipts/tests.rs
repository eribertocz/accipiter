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
        key: &ObjectKey,
        bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.0.lock().unwrap().insert(key.clone(), bytes);
        ready(Ok(ConditionalWrite::Written(Version::new(None, None))))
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

/// The owner digest key of the tests (OPS-2.14a).
fn key() -> OwnerDigestKey {
    OwnerDigestKey::new(&[3; 32])
}

fn request_id() -> RequestId {
    RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8057").unwrap()
}

fn receipt() -> SignedReceipt {
    SignedReceipt::try_from("header.payload.signature".to_owned()).unwrap()
}

#[test]
fn api_4_2_the_owner_reads_the_kept_receipt() {
    let receipts = DurableReceipts::new(Memory::default(), key());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let found = block_on(receipts.find(request_id(), &analyst)).unwrap();
    assert_eq!(found, Some(receipt()));
}

#[test]
fn err_1_7_another_identity_and_an_unknown_request_find_the_same_nothing() {
    let receipts = DurableReceipts::new(Memory::default(), key());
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
    let receipts = DurableReceipts::new(&store, key());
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
fn job_2_3_the_receipt_of_the_last_run_takes_the_place_of_the_one_before() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store, key());
    let analyst = owner("company", "analyst-1");
    let second = SignedReceipt::try_from("header.second.signature".to_owned()).unwrap();
    for receipt in [&receipt(), &second] {
        block_on(receipts.keep_again(request_id(), &analyst, receipt)).unwrap();
        let found = block_on(receipts.find(request_id(), &analyst)).unwrap();
        assert_eq!(found.as_ref(), Some(receipt));
    }
    let other = owner("company", "analyst-2");
    let refused = block_on(receipts.keep_again(request_id(), &other, &receipt()));
    assert_eq!(refused, Err(StoreError::Unavailable));
    assert_eq!(
        block_on(receipts.find(request_id(), &analyst)),
        Ok(Some(second))
    );
}

/// The object of the receipt of `request_id()` with the owner line `owner`.
fn written_with_owner(store: &Memory, owner: &str) {
    let key = ObjectKey::new(&format!("receipts/{}", request_id())).unwrap();
    let content = format!("{owner}\nheader.payload.signature\n");
    store.0.lock().unwrap().insert(key, content.into_bytes());
}

/// The owner line of the receipt of `request_id()`.
fn owner_line(store: &Memory) -> String {
    let objects = store.0.lock().unwrap();
    let content = String::from_utf8(objects.values().next().unwrap().clone()).unwrap();
    content.lines().next().unwrap().to_owned()
}

/// The digest of `owner` without its prefix `k1:`: 64 hexadecimal characters.
fn without_prefix(owner: &ReceiptOwner) -> String {
    let digest = key().digest(&owner.issuer_id, &owner.subject);
    digest.strip_prefix("k1:").unwrap().to_owned()
}

// Covers: architecture/storage.md#21
#[test]
fn ops_2_14b_row_21_an_owner_line_without_its_prefix_matches_nobody_and_is_not_changed() {
    let store = Memory::default();
    let analyst = owner("company", "analyst-1");
    let line = without_prefix(&analyst);
    let sha_256 = "0f".repeat(32);
    for line in [line, sha_256] {
        assert_eq!(line.len(), 64);
        written_with_owner(&store, &line);
        let receipts = DurableReceipts::new(&store, key());
        assert_eq!(block_on(receipts.find(request_id(), &analyst)), Ok(None));
        assert_eq!(owner_line(&store), line);
    }
}

#[test]
fn ops_2_14_ops_2_14b_row_22_a_receipt_is_delivered_to_its_owner_only() {
    let store = Memory::default();
    let analyst = owner("company", "analyst-1");
    written_with_owner(&store, &key().digest(&analyst.issuer_id, &analyst.subject));
    let receipts = DurableReceipts::new(&store, key());
    assert_eq!(
        block_on(receipts.find(request_id(), &analyst)),
        Ok(Some(receipt()))
    );
    let other = owner("company", "analyst-2");
    assert_eq!(block_on(receipts.find(request_id(), &other)), Ok(None));
}

#[test]
fn ops_2_14b_a_stored_value_of_another_form_matches_no_owner() {
    let store = Memory::default();
    written_with_owner(&store, "k2:not-a-digest");
    let receipts = DurableReceipts::new(&store, key());
    let analyst = owner("company", "analyst-1");
    assert_eq!(block_on(receipts.find(request_id(), &analyst)), Ok(None));
}

#[test]
fn ops_2_14c_row_25_a_receipt_is_kept_with_the_digest_of_its_owner() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store, key());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let line = owner_line(&store);
    assert_eq!(line, key().digest(&analyst.issuer_id, &analyst.subject));
    assert_eq!(line.strip_prefix("k1:").map(str::len), Some(64));
    assert_eq!(
        block_on(receipts.find(request_id(), &analyst)),
        Ok(Some(receipt()))
    );
}

#[test]
fn ops_2_14_ops_2_14a_row_27_no_object_holds_the_identity_or_the_key() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store, OwnerDigestKey::new(&[b'K'; 32]));
    let analyst = owner("https-login-example", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    let objects = store.0.lock().unwrap();
    for content in objects.values() {
        let text = String::from_utf8_lossy(content);
        for forbidden in ["https-login-example", "analyst-1", "KKKKKKKK"] {
            assert!(!text.contains(forbidden), "{text}");
        }
    }
}

#[test]
fn adm_10_9_a_kept_receipt_has_its_form_and_a_changed_one_has_not() {
    let store = Memory::default();
    let receipts = DurableReceipts::new(&store, key());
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
    let receipts = DurableReceipts::new(Memory::default(), key());
    let analyst = owner("company", "analyst-1");
    block_on(receipts.keep(request_id(), &analyst, &receipt())).unwrap();
    assert_eq!(
        block_on(receipts.find_any(request_id())),
        Ok(Some(receipt()))
    );
    let unknown = RequestId::parse("01890a5d-ac96-774b-bcce-b302099a8058").unwrap();
    assert_eq!(block_on(receipts.find_any(unknown)), Ok(None));
}

#[test]
fn adm_10_9_ops_2_14c_row_26_a_kept_receipt_has_its_form_only_with_an_owner_digest() {
    let analyst = owner("company", "analyst-1");
    let receipt_key = ObjectKey::new(&format!("receipts/{}", request_id())).unwrap();
    let form = |owner: &str| {
        let content = format!("{owner}\nheader.payload.signature\n");
        kept_receipt_form(&receipt_key, content.as_bytes())
    };
    let digest = key().digest(&analyst.issuer_id, &analyst.subject);
    assert_eq!(form(&digest), ObjectForm::Valid);
    for other in [&without_prefix(&analyst), "k2:00", "k1:", "K1:00"] {
        assert_eq!(form(other), ObjectForm::Invalid, "{other}");
    }
}
