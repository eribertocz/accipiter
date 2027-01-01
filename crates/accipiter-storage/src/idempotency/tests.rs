use accipiter_contracts::IdempotencyKey;
use accipiter_ports::{IssuerId, RequestOwner, Subject};

use super::*;
use crate::test_store::{Memory, block_on};

fn owner_of(subject: &str, key: &str) -> KeyOwner {
    KeyOwner {
        owner: RequestOwner {
            issuer_id: IssuerId::new("company".to_owned()).unwrap(),
            subject: Subject::new(subject.to_owned()).unwrap(),
        },
        key: IdempotencyKey::try_from(key.to_owned()).unwrap(),
    }
}

fn id(last: char) -> RequestId {
    RequestId::parse(&format!("01890a5d-ac96-774b-bcce-b302099a805{last}")).unwrap()
}

fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

fn claim<'a>(
    key: &'a KeyOwner,
    content: &'a str,
    request_id: RequestId,
    now: i128,
) -> KeyClaim<'a> {
    KeyClaim {
        key,
        content,
        request_id,
        now: at(now),
    }
}

fn held(request_id: RequestId, stage: KeyStage) -> Claimed {
    Claimed::Held(KeptKey { request_id, stage })
}

fn keys(store: &Memory) -> WorkIdempotencyKeys<&Memory> {
    WorkIdempotencyKeys::new(store, OwnerDigestKey::new(&[3; 32]))
}

#[test]
fn rec_10_3b_one_request_takes_a_key_and_the_others_learn_which() {
    let store = Memory::default();
    let (keys, key) = (keys(&store), owner_of("analyst-1", "key-1"));
    let taken = |content, request, now| block_on(keys.claim(&claim(&key, content, request, now)));
    assert_eq!(taken("{1}", id('1'), 0), Ok(Claimed::First));
    assert_eq!(
        taken("{1}", id('2'), 1),
        Ok(held(id('1'), KeyStage::InProgress))
    );
    assert_eq!(taken("{2}", id('3'), 1), Ok(Claimed::Conflict));
    block_on(keys.settle(&key, id('1'), Some(KeyStage::Job))).unwrap();
    assert_eq!(taken("{1}", id('2'), 1), Ok(held(id('1'), KeyStage::Job)));
    let other = owner_of("analyst-2", "key-1");
    let first = block_on(keys.claim(&claim(&other, "{2}", id('4'), 1)));
    assert_eq!(
        first,
        Ok(Claimed::First),
        "the key of another user (REC-10.2)"
    );
}

#[test]
fn rec_10_3a_a_request_that_failed_frees_its_key_and_only_its_own() {
    let store = Memory::default();
    let (keys, key) = (keys(&store), owner_of("analyst-1", "key-1"));
    block_on(keys.claim(&claim(&key, "{1}", id('1'), 0))).unwrap();
    block_on(keys.settle(&key, id('2'), None)).unwrap();
    let next = claim(&key, "{2}", id('2'), 1);
    assert_eq!(block_on(keys.claim(&next)), Ok(Claimed::Conflict));
    block_on(keys.settle(&key, id('1'), None)).unwrap();
    assert_eq!(block_on(keys.claim(&next)), Ok(Claimed::First));
}

#[test]
fn rec_10_3b_one_of_those_that_wait_takes_the_key_over() {
    let store = Memory::default();
    let (keys, key) = (keys(&store), owner_of("analyst-1", "key-1"));
    block_on(keys.claim(&claim(&key, "{1}", id('1'), 0))).unwrap();
    let second = claim(&key, "{1}", id('2'), 1);
    assert_eq!(block_on(keys.take_over(&second, id('1'))), Ok(true));
    let third = claim(&key, "{1}", id('3'), 1);
    assert_eq!(block_on(keys.take_over(&third, id('1'))), Ok(false));
    let found = block_on(keys.claim(&third));
    assert_eq!(found, Ok(held(id('2'), KeyStage::InProgress)));
}

#[test]
fn rec_10_6_a_key_is_free_after_a_day_and_the_pass_removes_it() {
    let store = Memory::default();
    let (keys, key) = (keys(&store), owner_of("analyst-1", "key-1"));
    block_on(keys.claim(&claim(&key, "{1}", id('1'), 0))).unwrap();
    let before = block_on(keys.claim(&claim(&key, "{2}", id('2'), 86_399)));
    assert_eq!(before, Ok(Claimed::Conflict));
    block_on(keys.remove_expired(at(86_399))).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 1);
    let after = block_on(keys.claim(&claim(&key, "{2}", id('2'), 86_400)));
    assert_eq!(after, Ok(Claimed::First));
    block_on(keys.remove_expired(at(86_400))).unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 0);
}

#[test]
fn rec_10_3b_neither_the_identity_nor_the_key_nor_the_request_can_be_read() {
    let store = Memory::default();
    let (keys, key) = (keys(&store), owner_of("analyst-1", "key-1"));
    block_on(keys.claim(&claim(&key, "SELECT secret", id('1'), 0))).unwrap();
    for (name, kept) in store.0.lock().unwrap().iter() {
        let text = format!("{name}{}", String::from_utf8(kept.bytes.clone()).unwrap());
        for word in ["analyst-1", "company", "key-1", "secret"] {
            assert!(!text.contains(word), "{text}");
        }
    }
}
