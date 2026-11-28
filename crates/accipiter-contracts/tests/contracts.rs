//! CON-1.1 to CON-1.3: every contract has a schema, an example and a type that follow each other.

#![cfg(test)]

mod common;

use accipiter_contracts::Contract;
use accipiter_contracts::canonical::{canonical_json, to_canonical_json};
use common::{contracts_directory, read_json};

const CONTRACT_COUNT: usize = 10;

#[test]
fn con_1_1_every_contract_has_a_schema_an_example_and_its_type() {
    let mut checked = 0;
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
            assert_eq!(version, <$type>::VERSION, $stem);
            let major = version.split('.').next().unwrap();
            assert_eq!(major, <$type>::MAJOR_VERSION.to_string(), $stem);
            assert_eq!(example["contract_version"], <$type>::VERSION, $stem);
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
fn con_1_2_every_example_reads_and_writes_back_its_canonical_json() {
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            let example = read_json(concat!("examples/", $stem, ".json"));
            let document: $type = accipiter_contracts::read_value(&example).unwrap();
            assert_eq!(
                to_canonical_json(&document).unwrap(),
                canonical_json(&example).unwrap(),
                $stem
            );
        };
    }
    for_each_contract!(check);
}

#[test]
fn con_1_2_every_example_reads_from_its_text() {
    macro_rules! check {
        ($stem:literal, $type:ty) => {
            let path = contracts_directory().join(concat!("examples/", $stem, ".json"));
            let text = std::fs::read_to_string(path).unwrap();
            let document: Result<$type, _> = accipiter_contracts::read_str(&text);
            assert!(document.is_ok(), $stem);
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
