//! Adoption at start-up with the example manifests of Mergus and the conformance models of
//! Menura at their pinned commits (TST-3.5), fetched by `just upstream`. Without them the tests
//! skip with one line, or fail when `CI` is set.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{ObjectKey, PublicationState, StoreError, TestClock, UtcTimestamp};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::*;

const MERGUS_COMMIT: &str = "d69708fd3ab479961c95923de346d6f1cbad10ba";
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";

/// The keys of the catalog documents the example manifests name: `ducklake:prod` at `42`.
const SCHEMA_KEY: &str = "ducklake%3Aprod/schema/42.json";
const STATE_KEY: &str = "ducklake%3Aprod/state/42.json";

/// The file `path` of the upstream `project`, or `None` when it is absent outside CI.
fn upstream(project: &str, commit: &str, path: &str) -> Option<Vec<u8>> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream")
        .join(project)
        .join(commit)
        .join(path);
    let Ok(bytes) = std::fs::read(&file) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "{} is absent: run `just upstream`",
            file.display()
        );
        println!("skip: the upstream test data is absent; run `just upstream`");
        return None;
    };
    Some(bytes)
}

fn mergus_example(name: &str) -> Option<Vec<u8>> {
    upstream(
        "mergus",
        MERGUS_COMMIT,
        &format!("schemas/mergus_manifest/v1/{name}"),
    )
}

/// The model, catalog schema and catalog state of one conformance model of Menura.
fn menura_model(name: &str) -> Option<[Vec<u8>; 3]> {
    let file = |file: &str| {
        upstream(
            "menura",
            MENURA_COMMIT,
            &format!("conformance/models/{name}/{file}"),
        )
    };
    Some([
        file("model.yaml")?,
        file("catalog-schema.json")?,
        file("catalog-state.json")?,
    ])
}

#[derive(Default)]
struct MemoryCatalog(Mutex<BTreeMap<String, Vec<u8>>>);

impl MemoryCatalog {
    /// A catalog where `manifest` is published in `prod` with the documents `schema` and `state`.
    fn published(manifest: &[u8], schema: &[u8], state: &[u8]) -> Self {
        let value: serde_json::Value = serde_json::from_slice(manifest).unwrap();
        let id = value["manifest_id"].as_str().unwrap();
        let catalog = Self::default();
        let pointer = format!(r#"{{"manifest_id":"{id}","moved_at":"2026-11-29T12:00:01.000Z"}}"#);
        catalog.put("envs/prod/latest", pointer.as_bytes());
        catalog.put(&format!("manifests/{id}.json"), manifest);
        catalog.put(SCHEMA_KEY, schema);
        catalog.put(STATE_KEY, state);
        catalog
    }

    fn put(&self, key: &str, bytes: &[u8]) {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
    }

    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

impl ReadOnlyStore for MemoryCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        std::future::ready(Ok(self.0.lock().unwrap().get(key.as_str()).cloned()))
    }
}

/// The fields of every event emitted, as text.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<BTreeMap<String, String>>>>);

struct Fields<'a>(&'a mut BTreeMap<String, String>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

impl Subscriber for Events {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = BTreeMap::new();
        fields.insert("target".to_owned(), event.metadata().target().to_owned());
        event.record(&mut Fields(&mut fields));
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(fields);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Runs `adopt` and returns the publications and the events it emitted.
fn adopted(
    catalog: Option<&MemoryCatalog>,
    model: Option<&[u8]>,
) -> (Publications, Vec<BTreeMap<String, String>>) {
    let events = Events::default();
    let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        1_764_417_601_000_000_000,
    ));
    let environment = MergusEnvironment::new("prod").unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let publications = tracing::subscriber::with_default(events.clone(), || {
        runtime.block_on(adopt(
            catalog.map(|catalog| (catalog, &environment)),
            model,
            &clock,
        ))
    });
    let events = events.0.lock().unwrap().clone();
    (publications, events)
}

/// Asserts that nothing is adopted and the alarm was recorded with the reason of `failure`.
fn assert_rejected(
    (publications, events): &(Publications, Vec<BTreeMap<String, String>>),
    failure: AdoptionFailure,
) {
    assert_eq!(publications.state(), &PublicationState::None);
    assert_eq!(publications.adoptions(), []);
    assert_eq!(
        publications.state().require().unwrap_err().text(),
        "ACC_REC_NO_DATA_PUBLICATION"
    );
    let metric = events
        .iter()
        .find(|event| event["target"] == "accipiter::metric")
        .unwrap();
    assert_eq!(metric["metric"], "accipiter_alarms_total");
    assert_eq!(metric["type"], "publication_rejected");
    let alarm = events
        .iter()
        .find(|event| event.contains_key("alarm"))
        .unwrap();
    assert_eq!(alarm["alarm"], "publication_rejected");
    assert_eq!(alarm["reason"], failure.reason());
}

#[test]
fn ses_6_2_a_valid_manifest_is_adopted_at_start_up() {
    let (Some(manifest), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let catalog = MemoryCatalog::published(&manifest, &schema, &state);
    let (publications, events) = adopted(Some(&catalog), None);
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    let adopted = publications.state().require().unwrap();
    assert_eq!(
        adopted.manifest_id().as_str(),
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );
    assert_eq!(adopted.catalog().schema(), schema.as_slice());
    let adoptions = publications.adoptions();
    assert_eq!(adoptions.len(), 1);
    assert_eq!(
        adoptions[0].adopted_at,
        UtcTimestamp::from_unix_nanoseconds(1_764_417_601_000_000_000)
    );
}

#[test]
fn ses_6_2_without_a_catalog_accipiter_starts_with_no_publication_and_an_alarm() {
    assert_rejected(&adopted(None, None), AdoptionFailure::NotConfigured);
}

#[test]
fn ses_6_2_an_invalid_manifest_a_missing_pointer_or_document_lead_to_none_and_an_alarm() {
    let (Some(valid), Some(invalid)) = (
        mergus_example("valid/first_manifest.json"),
        mergus_example("invalid/unknown_level.json"),
    ) else {
        return;
    };
    let catalog = MemoryCatalog::published(&invalid, b"{}", b"{}");
    assert_rejected(
        &adopted(Some(&catalog), None),
        AdoptionFailure::ManifestInvalid,
    );
    let catalog = MemoryCatalog::published(&valid, b"{}", b"{}");
    catalog.remove("envs/prod/latest");
    assert_rejected(
        &adopted(Some(&catalog), None),
        AdoptionFailure::PointerMissing,
    );
    let catalog = MemoryCatalog::published(&valid, b"{}", b"{}");
    catalog.remove(STATE_KEY);
    assert_rejected(
        &adopted(Some(&catalog), None),
        AdoptionFailure::CatalogDocumentMissing,
    );
}

#[test]
fn ses_6_3_a_model_that_breaks_the_state_fails_in_strict_mode() {
    let (Some(manifest), Some([model, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-other-schema-001"),
    ) else {
        return;
    };
    let catalog = MemoryCatalog::published(&manifest, &schema, &state);
    assert_rejected(
        &adopted(Some(&catalog), Some(&model)),
        AdoptionFailure::ModelInvalid,
    );
}

#[test]
fn ses_6_3_an_active_model_valid_against_the_state_is_adopted() {
    let (Some(manifest), Some([model, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let catalog = MemoryCatalog::published(&manifest, &schema, &state);
    let (publications, events) = adopted(Some(&catalog), Some(&model));
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    assert!(publications.state().require().is_ok());
}
