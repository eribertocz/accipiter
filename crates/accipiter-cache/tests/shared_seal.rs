//! A stored entry that is altered, cut or lengthened anywhere gives no data (CCH-4.3).

#![cfg(test)]

mod cache_support;

use std::sync::LazyLock;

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
