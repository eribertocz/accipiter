//! Reading a publication from the Mergus catalog (SES-6.2, SES-6.6), with the example manifests
//! Mergus publishes at the commit Accipiter pins (TST-3.5), fetched by `just upstream` into
//! `target/upstream/mergus/<commit>/`. Without them the tests skip with one line, or fail when
//! `CI` is set.

#![cfg(test)]

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Mutex;

use accipiter_ports::{ObjectKey, PublicationState, ReadOnlyStore, StoreError, UtcTimestamp};
use accipiter_session::{AdoptionFailure, MergusEnvironment, Publications, read_publication};
use serde_json::Value;

/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "d69708fd3ab479961c95923de346d6f1cbad10ba";

/// The keys of the catalog documents both example manifests name: `ducklake:prod` at `42`.
const SCHEMA_KEY: &str = "ducklake%3Aprod/schema/42.json";
const STATE_KEY: &str = "ducklake%3Aprod/state/42.json";

/// The example manifests of `valid` or `invalid`, by file name, or `None` when the upstream data
/// is absent outside CI.
fn examples(kind: &str) -> Option<BTreeMap<String, Vec<u8>>> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/mergus")
        .join(MERGUS_COMMIT)
        .join("schemas/mergus_manifest/v1")
        .join(kind);
    let Ok(entries) = std::fs::read_dir(&directory) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "the Mergus examples are absent: run `just upstream`"
        );
        println!("skip: the Mergus examples are absent; run `just upstream`");
        return None;
    };
    let mut files = BTreeMap::new();
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    assert!(!files.is_empty(), "no example in {}", directory.display());
    Some(files)
}

/// A catalog in memory, or an unreachable one.
#[derive(Default)]
struct MemoryCatalog {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    unreachable: bool,
}

impl MemoryCatalog {
    fn put(&self, key: &str, bytes: &[u8]) {
        self.objects
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
    }

    fn remove(&self, key: &str) {
        self.objects.lock().unwrap().remove(key);
    }
}

impl ReadOnlyStore for MemoryCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        let read = if self.unreachable {
            Err(StoreError::Unavailable)
        } else {
            Ok(self.objects.lock().unwrap().get(key.as_str()).cloned())
        };
        std::future::ready(read)
    }
}

fn manifest_id(manifest: &[u8]) -> String {
    let value: Value = serde_json::from_slice(manifest).unwrap();
    value["manifest_id"].as_str().unwrap().to_owned()
}

fn pointer(id: &str) -> Vec<u8> {
    format!(r#"{{"manifest_id":"{id}","moved_at":"2026-11-29T12:00:01.000Z"}}"#).into_bytes()
}

/// A catalog with `manifest` published in `prod`: pointer, manifest and both documents.
fn published(manifest: &[u8]) -> MemoryCatalog {
    let catalog = MemoryCatalog::default();
    let id = manifest_id(manifest);
    catalog.put("envs/prod/latest", &pointer(&id));
    catalog.put(&format!("manifests/{id}.json"), manifest);
    catalog.put(SCHEMA_KEY, b"catalog schema");
    catalog.put(STATE_KEY, b"catalog state");
    catalog
}

fn prod() -> MergusEnvironment {
    MergusEnvironment::new("prod").unwrap()
}

#[tokio::test]
async fn ses_6_2_a_valid_manifest_is_adopted() {
    let Some(valid) = examples("valid") else {
        return;
    };
    for (name, manifest) in valid {
        let publication = read_publication(&published(&manifest), &prod())
            .await
            .unwrap_or_else(|failure| panic!("{name}: {failure}"));
        assert_eq!(publication.manifest_id.as_str(), manifest_id(&manifest));
        assert_eq!(publication.catalog.schema(), b"catalog schema");
        assert_eq!(publication.catalog.state(), b"catalog state");
        let document: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        let tables = document["tables"].as_array().unwrap();
        assert_eq!(publication.tables.len(), tables.len(), "{name}");
        assert_eq!(
            publication.published_at.as_str(),
            document["published_at"].as_str().unwrap(),
            "{name}"
        );
        for (read, stated) in publication.tables.iter().zip(tables) {
            assert_eq!(
                read.physical,
                stated["physical"].as_str().unwrap(),
                "{name}"
            );
            assert_eq!(
                read.location,
                stated["location"].as_str().unwrap(),
                "{name}"
            );
        }
        let mut publications = Publications::new();
        let at = UtcTimestamp::from_unix_nanoseconds(1);
        publications.adopt(publication, at);
        assert_eq!(publications.adoptions().len(), 1, "{name}");
        assert!(publications.state().require().is_ok(), "{name}");
    }
}

#[tokio::test]
async fn ses_6_2_an_invalid_manifest_is_not_adopted() {
    let Some(invalid) = examples("invalid") else {
        return;
    };
    for (name, manifest) in invalid {
        let failure = read_publication(&published(&manifest), &prod()).await;
        assert_eq!(failure, Err(AdoptionFailure::ManifestInvalid), "{name}");
    }
}

#[tokio::test]
async fn ses_6_2_a_manifest_that_is_not_json_or_not_the_one_named_is_not_adopted() {
    let Some(valid) = examples("valid") else {
        return;
    };
    let manifest = &valid["first_manifest.json"];
    let catalog = published(manifest);
    catalog.put(
        "envs/prod/latest",
        &pointer("00f067aa0ba902b7a3ce929d0e0e4736"),
    );
    catalog.put("manifests/00f067aa0ba902b7a3ce929d0e0e4736.json", manifest);
    let failure = read_publication(&catalog, &prod()).await;
    assert_eq!(failure, Err(AdoptionFailure::ManifestInvalid));
    catalog.put("manifests/00f067aa0ba902b7a3ce929d0e0e4736.json", b"{");
    let failure = read_publication(&catalog, &prod()).await;
    assert_eq!(failure, Err(AdoptionFailure::ManifestInvalid));
}

#[tokio::test]
async fn ses_6_2_a_missing_pointer_manifest_or_catalog_document_is_not_adopted() {
    let Some(valid) = examples("valid") else {
        return;
    };
    let manifest = &valid["first_manifest.json"];
    let id = manifest_id(manifest);
    let cases = [
        ("envs/prod/latest", AdoptionFailure::PointerMissing),
        (
            &format!("manifests/{id}.json") as &str,
            AdoptionFailure::ManifestMissing,
        ),
        (SCHEMA_KEY, AdoptionFailure::CatalogDocumentMissing),
        (STATE_KEY, AdoptionFailure::CatalogDocumentMissing),
    ];
    for (missing, expected) in cases {
        let catalog = published(manifest);
        catalog.remove(missing);
        let failure = read_publication(&catalog, &prod()).await;
        assert_eq!(failure, Err(expected), "{missing}");
    }
    let other = MergusEnvironment::new("staging").unwrap();
    let failure = read_publication(&published(manifest), &other).await;
    assert_eq!(failure, Err(AdoptionFailure::PointerMissing));
}

#[tokio::test]
async fn ses_6_2_an_invalid_pointer_is_not_adopted() {
    let catalog = MemoryCatalog::default();
    for pointer in [
        &b"not json"[..],
        br#"{"manifest_id":"4bf92f3577b34da6a3ce929d0e0e4736"}"#,
        br#"{"manifest_id":"../../secret","moved_at":"2026-11-29T12:00:01.000Z"}"#,
        br#"{"manifest_id":"00000000000000000000000000000000","moved_at":"x"}"#,
        br#"{"manifest_id":"4bf92f3577b34da6a3ce929d0e0e4736","moved_at":"x","x":1}"#,
    ] {
        catalog.put("envs/prod/latest", pointer);
        let failure = read_publication(&catalog, &prod()).await;
        assert_eq!(failure, Err(AdoptionFailure::PointerInvalid));
    }
}

#[tokio::test]
async fn ses_6_2_an_unreachable_catalog_is_not_adopted() {
    let catalog = MemoryCatalog {
        unreachable: true,
        ..MemoryCatalog::default()
    };
    let failure = read_publication(&catalog, &prod()).await;
    assert_eq!(failure, Err(AdoptionFailure::CatalogUnavailable));
    let publications = Publications::new();
    assert_eq!(publications.state(), &PublicationState::None);
    assert_eq!(
        publications.state().require().unwrap_err().text(),
        "ACC_REC_NO_DATA_PUBLICATION"
    );
}
