//! A stored entry that is altered, cut or lengthened anywhere gives no data (CCH-4.3).

#![cfg(test)]

mod cache_support;

use std::sync::LazyLock;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use cache_support::key;
use cache_support::shared::{Installation, found, run, settle};
use proptest::prelude::*;

/// The name and the bytes of a stored entry.
static ENTRY: LazyLock<(String, Vec<u8>)> = LazyLock::new(|| {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 40).await;
        let name = installation.only_name();
        let object = installation.store.get(&name).unwrap();
        (name, object)
    })
});

/// What is done to the entry.
#[derive(Debug, Clone)]
enum Damage {
    Alter(prop::sample::Index, u8),
    Cut(prop::sample::Index),
    Take(prop::sample::Index),
    Insert(prop::sample::Index, u8),
    Lengthen(Vec<u8>),
}

impl Damage {
    fn done_to(self, mut object: Vec<u8>) -> Vec<u8> {
        let length = object.len();
        match self {
            Self::Alter(at, with) => object[at.index(length)] ^= with,
            Self::Cut(at) => object.truncate(at.index(length)),
            Self::Take(at) => {
                object.remove(at.index(length));
            }
            Self::Insert(at, byte) => object.insert(at.index(length), byte),
            Self::Lengthen(more) => object.extend(more),
        }
        object
    }
}

fn damage() -> impl Strategy<Value = Damage> {
    let at = any::<prop::sample::Index>;
    prop_oneof![
        (at(), 1..=u8::MAX).prop_map(|(at, with)| Damage::Alter(at, with)),
        at().prop_map(Damage::Cut),
        at().prop_map(Damage::Take),
        (at(), any::<u8>()).prop_map(|(at, byte)| Damage::Insert(at, byte)),
        prop::collection::vec(any::<u8>(), 1..100).prop_map(Damage::Lengthen),
    ]
}

/// `object` of the entry `abc`, opened as CCH-4.1 to CCH-4.2a state, with `from` replaced by `to`,
/// of the same length, and sealed again.
fn resealed(object: &[u8], from: &str, to: &str) -> Vec<u8> {
    let place = key("abc").partition;
    let place = format!(
        r#"{{"dialect":"{}","engine_version":"{}","format":1,"key":"abc"}}"#,
        place.dialect, place.engine_version
    );
    let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[1; 32]).unwrap());
    let (header, sealed) = object.split_at(29);
    let nonce = |bytes: &[u8]| Nonce::try_assume_unique_for_key(bytes).unwrap();
    let mut clear = sealed.to_vec();
    let opened = cipher.open_in_place(nonce(&header[17..]), Aad::from(&place), &mut clear);
    let mut clear = opened.unwrap().to_vec();
    let at = clear
        .windows(from.len())
        .position(|text| text == from.as_bytes());
    clear[at.unwrap()..][..to.len()].copy_from_slice(to.as_bytes());
    let fresh = [9; 12];
    cipher
        .seal_in_place_append_tag(nonce(&fresh), Aad::from(&place), &mut clear)
        .unwrap();
    [&header[..17], &fresh, &clear].concat()
}

#[test]
fn cch_4_2a_an_entry_of_a_mark_this_replica_does_not_know_is_a_miss_and_stays() {
    let (name, whole) = &*ENTRY;
    run(async {
        let installation = Installation::new();
        installation
            .store
            .put(name, resealed(whole, r#""mark":0"#, r#""mark":0"#));
        assert!(found(&installation.replica(), "abc").await.is_some());
        installation
            .store
            .put(name, resealed(whole, r#""mark":0"#, r#""mark":3"#));
        assert_eq!(found(&installation.replica(), "abc").await, None);
        settle().await;
        assert_eq!(installation.corrupt.told(), 0);
        assert_eq!(installation.only_name(), *name);
    });
}

#[test]
fn cch_4_3_an_entry_whose_metadata_does_not_describe_its_rows_does_not_verify() {
    let (name, whole) = &*ENTRY;
    run(async {
        for (from, to) in [(r#""rows":"#, r#""rows";"#), (r#""table":"#, r#""tablo":"#)] {
            let installation = Installation::new();
            installation.store.put(name, resealed(whole, from, to));
            assert_eq!(found(&installation.replica(), "abc").await, None, "{to}");
            settle().await;
            assert_eq!(installation.corrupt.told(), 1);
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn cch_4_3_an_object_damaged_anywhere_gives_no_data_and_the_execution_answers(
        damage in damage()
    ) {
        let (name, whole) = &*ENTRY;
        let damaged = damage.done_to(whole.clone());
        prop_assume!(damaged != *whole);
        let (missed, told, computed, answered) = run(async {
            let installation = Installation::new();
            installation.store.put(name, damaged);
            let missed = found(&installation.replica(), "abc").await;
            settle().await;
            let told = installation.corrupt.told();
            // The execution computes it again and its entry takes the place of the other.
            let computed = installation.stored("abc", 40).await;
            (missed, told, computed, found(&installation.replica(), "abc").await)
        });
        prop_assert_eq!(missed, None);
        prop_assert_eq!(told, 1);
        prop_assert_eq!(answered, Some(computed));
    }
}
