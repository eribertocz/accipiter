//! CON-1.1 to CON-1.3: every contract has a schema, an example and a type that follow each other.

#![cfg(test)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::Contract;
use accipiter_contracts::canonical::{canonical_json, to_canonical_json};
use accipiter_contracts::documents::capabilities::contract_versions;
use common::{contracts_directory, read_json};
use serde_json::Value;

const CONTRACT_COUNT: usize = 10;

/// A version: major, minor and patch.
type Version = (u64, u64, u64);

/// The contracts of `contracts-ahead.json`, which `scripts/ci/check_contract_versions.py` reads
/// too: those written before their code, each with the version of Accipiter that catches up.
struct Ahead {
    /// The contracts no function serves before that version. Their schema and example may not
    /// read as the type of this version, and may change without a new version, because nobody
    /// ever received a document of them.
    not_served: BTreeMap<String, Version>,
    /// The contracts that are served, and whose schema and example may be one MINOR version
    /// ahead of the code.
    one_minor_ahead: BTreeMap<String, Version>,
}

impl Ahead {
    fn read() -> Self {
        let lists: Value = serde_json::from_str(include_str!("contracts-ahead.json")).unwrap();
        let list = |name: &str| {
            let entries = lists[name].as_object().unwrap();
            let entry = |(contract, version): (&String, &Value)| {
                (contract.clone(), version_of(version.as_str().unwrap()))
            };
            entries.iter().map(entry).collect()
        };
        Self {
            not_served: list("not_served"),
            one_minor_ahead: list("one_minor_ahead"),
        }
    }

    fn serves(&self, contract: &str) -> bool {
        !self.not_served.contains_key(contract)
    }

    /// Whether `written`, the version of the schema and the example of `contract`, may stand
    /// with `code`, the version of its type.
    fn admits(&self, contract: &str, written: &str, code: &str) -> bool {
        let (major, minor, _) = version_of(code);
        written == code
            || (self.one_minor_ahead.contains_key(contract)
                && version_of(written) == (major, minor + 1, 0))
    }

    /// The contracts whose version `version` reached.
    fn reached(&self, version: Version) -> Vec<&str> {
        self.not_served
            .iter()
            .chain(&self.one_minor_ahead)
            .filter(|(_, arrives)| **arrives <= version)
            .map(|(contract, _)| contract.as_str())
            .collect()
    }
}

/// The version `text`, written `MAJOR.MINOR.PATCH`.
fn version_of(text: &str) -> Version {
    let parts: Vec<u64> = text.split('.').map(|part| part.parse().unwrap()).collect();
    match parts.as_slice() {
        [major, minor, patch] => (*major, *minor, *patch),
        _ => panic!("{text} is not a version"),
    }
}

/// `document` without its `contract_version`, in its canonical form.
fn without_version(mut document: Value) -> String {
    let members = document.as_object_mut().unwrap();
    assert!(members.remove("contract_version").is_some());
    canonical_json(&document).unwrap()
}

#[test]
fn dis_7_1a_the_capabilities_state_the_version_of_every_contract_but_the_one_of_jobs() {
    let mut written = BTreeMap::new();
    macro_rules! version {
        ($stem:literal, $type:ty) => {
            written.insert(<$type>::NAME.to_owned(), <$type>::VERSION.to_owned());
        };
    }
    for_each_contract!(version);
    // No function answers or reads it before 0.11.0.
    assert!(written.remove("accipiter.job").is_some());
    let stated = contract_versions().unwrap().into_iter();
    let stated: BTreeMap<String, String> = stated
        .map(|(name, version)| (name, version.as_str().to_owned()))
        .collect();
    assert_eq!(stated, written);
}

#[test]
fn con_1_1_every_contract_has_a_schema_an_example_and_its_type() {
    let (ahead, mut checked) = (Ahead::read(), 0);
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            let schema = read_json(concat!("schemas/", $stem, ".schema.json"));
            let example = read_json(concat!("examples/", $stem, ".json"));
            assert_eq!(
                schema["properties"]["contract"]["const"],
                <$type>::NAME,
                $stem
            );
            assert_eq!(example["contract"], <$type>::NAME, $stem);
            let identifier = schema["$id"].as_str().unwrap();
            let version = identifier.rsplit('/').next().unwrap();
            assert!(
                ahead.admits(<$type>::NAME, version, <$type>::VERSION),
                concat!($stem, ": the schema is not of the version of the code")
            );
            let major = version.split('.').next().unwrap();
            assert_eq!(major, <$type>::MAJOR_VERSION.to_string(), $stem);
            assert_eq!(example["contract_version"], version, $stem);
            checked += 1;
        };
    }
    for_each_contract!(check);
    assert_eq!(checked, CONTRACT_COUNT);
    let schemas = std::fs::read_dir(contracts_directory().join("schemas"))
        .unwrap()
        .count();
    assert_eq!(schemas, CONTRACT_COUNT);
}

#[test]
fn con_1_2_a_contract_leaves_the_lists_when_its_version_arrives() {
    let list = |contract: &str, version| BTreeMap::from([(contract.to_owned(), version)]);
    let example = Ahead {
        not_served: list("a", (0, 7, 0)),
        one_minor_ahead: list("b", (0, 10, 0)),
    };
    assert_eq!(example.reached((0, 6, 9)), [""; 0]);
    assert_eq!(example.reached((0, 7, 0)), ["a"]);
    assert_eq!(example.reached((0, 10, 0)), ["a", "b"]);
    let ahead = Ahead::read();
    assert_eq!(
        ahead.reached(version_of(env!("CARGO_PKG_VERSION"))),
        [""; 0],
        "the code caught up: take them out of contracts-ahead.json"
    );
    let mut known = BTreeSet::new();
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            known.insert(<$type>::NAME);
        };
    }
    for_each_contract!(check);
    for contract in ahead.not_served.keys().chain(ahead.one_minor_ahead.keys()) {
        assert!(known.contains(contract.as_str()), "{contract} is unknown");
    }
    for contract in ahead.one_minor_ahead.keys() {
        assert!(ahead.serves(contract), "{contract} is in both lists");
    }
}

/// A served contract in a list could change without a new version, so what both lists hold is
/// fixed here too: adding to them takes a change of this test. The version 1.1.0 of the
/// capabilities is published before the code that serves it (#515).
#[test]
fn con_1_2_only_the_capabilities_may_run_ahead_until_0_9_0() {
    let ahead = Ahead::read();
    assert_eq!(ahead.not_served, BTreeMap::new());
    let capabilities = BTreeMap::from([("accipiter.capabilities".to_owned(), (0, 9, 0))]);
    assert_eq!(ahead.one_minor_ahead, capabilities);
}

#[test]
fn con_1_2_only_a_listed_contract_may_be_ahead_and_by_one_minor_version() {
    let ahead = Ahead {
        not_served: BTreeMap::from([("a".to_owned(), (0, 7, 0))]),
        one_minor_ahead: BTreeMap::from([("b".to_owned(), (0, 7, 0))]),
    };
    for written in ["1.2.0", "1.3.0"] {
        assert!(ahead.admits("b", written, "1.2.0"), "{written}");
    }
    for written in ["1.1.0", "1.2.1", "1.3.1", "1.4.0", "2.0.0", "2.3.0"] {
        assert!(!ahead.admits("b", written, "1.2.0"), "{written}");
    }
    for contract in ["a", "c"] {
        assert!(ahead.admits(contract, "1.2.0", "1.2.0"));
        assert!(!ahead.admits(contract, "1.3.0", "1.2.0"), "{contract}");
    }
}

/// The document the code writes is the example, which `scripts/check_examples.py` validates
/// against the schema: also when the schema is one MINOR version ahead, apart from the version.
#[test]
fn con_1_2_every_example_reads_and_writes_back_its_canonical_json() {
    let ahead = Ahead::read();
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            if ahead.serves(<$type>::NAME) {
                let example = read_json(concat!("examples/", $stem, ".json"));
                let document: $type = accipiter_contracts::read_value(&example).unwrap();
                let written = to_canonical_json(&document).unwrap();
                if example["contract_version"] == <$type>::VERSION {
                    assert_eq!(written, canonical_json(&example).unwrap(), $stem);
                }
                assert_eq!(
                    without_version(serde_json::from_str(&written).unwrap()),
                    without_version(example),
                    $stem
                );
            }
        };
    }
    for_each_contract!(check);
}

#[test]
fn con_1_2_every_example_reads_from_its_text() {
    let ahead = Ahead::read();
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            if ahead.serves(<$type>::NAME) {
                let path = contracts_directory().join(concat!("examples/", $stem, ".json"));
                let text = std::fs::read_to_string(path).unwrap();
                let document: Result<$type, _> = accipiter_contracts::read_str(&text);
                assert!(document.is_ok(), $stem);
            }
        };
    }
    for_each_contract!(check);
}

#[test]
fn con_1_3_every_schema_and_type_names_an_accipiter_contract() {
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            assert_eq!(<$type>::NAME, concat!("accipiter.", $stem));
        };
    }
    for_each_contract!(check);
    for entry in std::fs::read_dir(contracts_directory().join("schemas")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let schema: serde_json::Value = serde_json::from_str(&text).unwrap();
        let name = schema["properties"]["contract"]["const"].as_str().unwrap();
        assert!(name.starts_with("accipiter."), "{name}");
    }
}
