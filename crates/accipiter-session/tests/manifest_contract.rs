//! The members that the Mergus manifest contract adds, `base_manifest_id` and `source_commit` in
//! 1.4.0 and `tables[].fingerprint` in 1.5.0, are accepted and ignored; a manifest of 1.3.0 or
//! 1.4.0 is read as before, and any other unknown member is refused (ADM-2.8). The manifests are the examples Mergus publishes at the commit Accipiter
//! pins (TST-3.5); without them the tests skip with one line, or fail when `CI` is set.

#![cfg(test)]

mod common;

use accipiter_session::{AdoptionFailure, MergusEnvironment, read_publication};
use common::world::{MemoryCatalog, SCHEMA_KEY, STATE_KEY, examples};
use serde_json::Value;

fn environment(name: &str) -> MergusEnvironment {
    MergusEnvironment::new(name).unwrap()
}

/// A catalog with `manifest` published in `environment`: pointer, manifest and both documents.
fn published_in(environment: &str, manifest: &[u8]) -> MemoryCatalog {
    let document: Value = serde_json::from_slice(manifest).unwrap();
    let id = document["manifest_id"].as_str().unwrap();
    let pointer = format!(r#"{{"manifest_id":"{id}","moved_at":"2026-11-29T12:00:01.000Z"}}"#);
    let catalog = MemoryCatalog::default();
    catalog.objects.lock().unwrap().extend([
        (format!("envs/{environment}/latest"), pointer.into_bytes()),
        (format!("manifests/{id}.json"), manifest.to_vec()),
        (SCHEMA_KEY.to_owned(), b"catalog schema".to_vec()),
        (STATE_KEY.to_owned(), b"catalog state".to_vec()),
    ]);
    catalog
}

/// The members that contract 1.4.0 adds to the manifest (ADM-2.8).
const MEMBERS_OF_1_4_0: [&str; 2] = ["base_manifest_id", "source_commit"];

/// The member that contract 1.5.0 adds to each table (ADM-2.8).
const MEMBER_OF_1_5_0: &str = "fingerprint";

/// Whether a table of `manifest` has the member of 1.5.0.
fn has_fingerprint(manifest: &Value) -> bool {
    let mut tables = manifest["tables"].as_array().unwrap().iter();
    tables.any(|table| table.get(MEMBER_OF_1_5_0).is_some())
}

#[tokio::test]
async fn adm_2_8_a_manifest_of_contract_1_5_0_is_adopted_and_its_fingerprint_changes_nothing() {
    let Some(valid) = examples() else {
        return;
    };
    let manifest = &valid["with_fingerprint.json"];
    let prod = environment("prod");
    let with_fingerprint = read_publication(&published_in("prod", manifest), &prod)
        .await
        .unwrap();
    let mut document: Value = serde_json::from_slice(manifest).unwrap();
    assert!(has_fingerprint(&document));
    for table in document["tables"].as_array_mut().unwrap() {
        table.as_object_mut().unwrap().remove(MEMBER_OF_1_5_0);
    }
    let changed = serde_json::to_vec(&document).unwrap();
    let without_fingerprint = read_publication(&published_in("prod", &changed), &prod)
        .await
        .unwrap();
    assert_eq!(with_fingerprint, without_fingerprint);
}

#[tokio::test]
async fn adm_2_8_a_fingerprint_is_a_string_and_any_other_member_of_a_table_is_refused() {
    let Some(valid) = examples() else {
        return;
    };
    let example: Value = serde_json::from_slice(&valid["with_fingerprint.json"]).unwrap();
    for (name, value) in [
        (MEMBER_OF_1_5_0, Value::from(1)),
        (MEMBER_OF_1_5_0, Value::Null),
        ("fingerprints", Value::from("ab")),
    ] {
        let mut document = example.clone();
        document["tables"][0][name] = value;
        let changed = serde_json::to_vec(&document).unwrap();
        let failure = read_publication(&published_in("prod", &changed), &environment("prod")).await;
        assert_eq!(failure, Err(AdoptionFailure::ManifestInvalid), "{name}");
    }
    let mut document = example;
    document[MEMBER_OF_1_5_0] = Value::from("ab");
    let changed = serde_json::to_vec(&document).unwrap();
    let failure = read_publication(&published_in("prod", &changed), &environment("prod")).await;
    assert_eq!(
        failure,
        Err(AdoptionFailure::ManifestInvalid),
        "of a table only"
    );
}

#[tokio::test]
async fn adm_2_8_a_manifest_of_contract_1_4_0_is_adopted_and_its_new_members_change_nothing() {
    let Some(valid) = examples() else {
        return;
    };
    let manifest = &valid["mixed_staging.json"];
    let staging = environment("staging");
    let with_members = read_publication(&published_in("staging", manifest), &staging)
        .await
        .unwrap();
    let mut document: Value = serde_json::from_slice(manifest).unwrap();
    assert!(!has_fingerprint(&document));
    for name in MEMBERS_OF_1_4_0 {
        let removed = document.as_object_mut().unwrap().remove(name);
        assert!(removed.is_some_and(|value| value.is_string()), "{name}");
    }
    let changed = serde_json::to_vec(&document).unwrap();
    let without_members = read_publication(&published_in("staging", &changed), &staging)
        .await
        .unwrap();
    assert_eq!(with_members, without_members);
}

#[tokio::test]
async fn adm_2_8_a_manifest_of_contract_1_3_0_is_still_adopted() {
    let Some(valid) = examples() else {
        return;
    };
    let manifest = &valid["first_manifest.json"];
    let document: Value = serde_json::from_slice(manifest).unwrap();
    for name in MEMBERS_OF_1_4_0 {
        assert_eq!(document.get(name), None);
    }
    assert!(!has_fingerprint(&document));
    assert!(
        read_publication(&published_in("prod", manifest), &environment("prod"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn adm_2_8_the_new_members_are_strings_and_any_other_member_is_refused() {
    let Some(valid) = examples() else {
        return;
    };
    let example: Value = serde_json::from_slice(&valid["mixed_staging.json"]).unwrap();
    for (name, value) in [
        ("base_manifest_id", Value::from(1)),
        ("source_commit", Value::Null),
        ("source_branch", Value::from("main")),
    ] {
        let mut document = example.clone();
        document[name] = value;
        let changed = serde_json::to_vec(&document).unwrap();
        let failure = read_publication(&published_in("prod", &changed), &environment("prod")).await;
        assert_eq!(failure, Err(AdoptionFailure::ManifestInvalid), "{name}");
    }
}
