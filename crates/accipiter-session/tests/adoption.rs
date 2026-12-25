//! Reading a publication from the Mergus catalog (SES-6.2, SES-6.6), the list of adopted
//! publications and its lookup (SES-4.1, SES-6.6) and the atomic replacement of the publication
//! offered (SES-6.5), with the example manifests Mergus publishes at the commit Accipiter pins
//! (TST-3.5), fetched by `just upstream` into `target/upstream/mergus/<commit>/`. Without them
//! the tests skip with one line, or fail when `CI` is set.

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Mutex;

use accipiter_ports::{
    AdoptedPublications, AdoptionLookupError, CurrentPublication, ManifestId, ObjectKey,
    PublicationState, ReadOnlyStore, StoreError, UtcTimestamp,
};
use accipiter_session::{
    AdoptionFailure, AdoptionList, MergusEnvironment, Publication, Publications, read_manifest,
    read_pointer, read_publication,
};
use common::{MemoryStore, Shared};
use serde_json::Value;

/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "18500eee8b6f0ca7aefe2bed6f863f5e76606696";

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

    fn list(
        &self,
        _: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        std::future::ready(Err(StoreError::Unavailable))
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
        let publications = Publications::new();
        let at = UtcTimestamp::from_unix_nanoseconds(1);
        publications.adopt(publication, at);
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
async fn adm_2_8_the_data_path_of_a_catalog_reaches_the_publication() {
    let Some(valid) = examples("valid") else {
        return;
    };
    let manifest = &valid["ducklake_location.json"];
    let publication = read_publication(&published(manifest), &prod())
        .await
        .unwrap();
    let document: Value = serde_json::from_slice(manifest).unwrap();
    let stated = document["catalogs"][0]["data_path"].as_str().unwrap();
    let catalog = publication.tables[0].catalog.as_ref().unwrap();
    assert_eq!(catalog.data_path.as_deref(), Some(stated));
}

#[tokio::test]
async fn adm_2_8_definition_and_pii_change_nothing_that_is_read() {
    let Some(valid) = examples("valid") else {
        return;
    };
    let manifest = &valid["with_pii.json"];
    let mut document: Value = serde_json::from_slice(manifest).unwrap();
    for table in document["tables"].as_array_mut().unwrap() {
        let members = table.as_object_mut().unwrap();
        members.remove("pii");
        members.insert("definition".to_owned(), Value::from("ab".repeat(32)));
    }
    let changed = serde_json::to_vec(&document).unwrap();
    let with_labels = read_publication(&published(manifest), &prod())
        .await
        .unwrap();
    let without_labels = read_publication(&published(&changed), &prod())
        .await
        .unwrap();
    assert_eq!(with_labels.tables, without_labels.tables);
    assert_eq!(with_labels.manifest(), without_labels.manifest());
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
    assert_eq!(publications.state(), PublicationState::None);
    assert_eq!(
        publications.state().require().unwrap_err().text(),
        "ACC_REC_NO_DATA_PUBLICATION"
    );
}

/// 2025-11-29T12:00:01.000000Z, in nanoseconds, plus `micros` microseconds and 999 nanoseconds
/// that the list drops.
fn instant(micros: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(1_764_417_601_000_000_000 + micros * 1_000 + 999)
}

/// The instant of `instant(micros)` as the list keeps it, to the microsecond.
fn kept(micros: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(1_764_417_601_000_000_000 + micros * 1_000)
}

/// The publications of the two valid examples, in a catalog where both are published, the
/// pointer naming `with_predecessor.json`.
fn both_published() -> Option<(MemoryCatalog, Publication, Publication)> {
    let valid = examples("valid")?;
    let catalog = published(&valid["first_manifest.json"]);
    let second = &valid["with_predecessor.json"];
    let second_id = manifest_id(second);
    catalog.put(&format!("manifests/{second_id}.json"), second);
    catalog.put("envs/prod/latest", &pointer(&second_id));
    let read = |id: &str| {
        let id = ManifestId::new(id).unwrap();
        futures_ready(read_manifest(&catalog, &id)).unwrap()
    };
    let first = read(&manifest_id(&valid["first_manifest.json"]));
    let second = read(&second_id);
    Some((catalog, first, second))
}

/// The output of `future`, which every store of these tests completes at its first poll.
fn futures_ready<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the memory catalog answers at once"),
    }
}

fn list(store: &Shared, catalog: MemoryCatalog) -> AdoptionList<Shared, MemoryCatalog> {
    AdoptionList::new(store.clone(), catalog, prod())
}

#[tokio::test]
async fn ses_6_1_the_pointer_and_the_manifest_it_names_are_read_apart() {
    let Some((catalog, _, second)) = both_published() else {
        return;
    };
    let named = read_pointer(&catalog, &prod()).await.unwrap();
    assert_eq!(named, second.manifest_id);
    let read = read_manifest(&catalog, &named).await.unwrap();
    assert_eq!(read, second);
}

#[tokio::test]
async fn ses_6_6_an_adopted_publication_is_one_canonical_object_of_the_list() {
    let Some((catalog, first, _)) = both_published() else {
        return;
    };
    let store = Shared::default();
    let entry = list(&store, catalog)
        .record(&first, instant(5))
        .await
        .unwrap();
    assert_eq!(entry.manifest_id(), &first.manifest_id);
    assert_eq!(entry.adopted_at(), kept(5));
    assert_eq!(entry.published_at(), &first.published_at);
    assert_eq!(
        store.0.keys(),
        ["adoptions/prod/4bf92f3577b34da6a3ce929d0e0e4736.json"]
    );
    let object = store
        .0
        .object("adoptions/prod/4bf92f3577b34da6a3ce929d0e0e4736.json")
        .unwrap();
    assert_eq!(
        String::from_utf8(object).unwrap(),
        format!(
            r#"{{"adopted_at":"2025-11-29T12:00:01.000005Z","environment":"prod","manifest_id":"4bf92f3577b34da6a3ce929d0e0e4736","published_at":"{}"}}"#,
            first.published_at.as_str()
        )
    );
}

#[tokio::test]
async fn ses_6_6_an_existing_object_is_kept_and_its_adopted_at_answered() {
    let Some((catalog, first, _)) = both_published() else {
        return;
    };
    let store = Shared::default();
    let one = list(&store, catalog);
    one.record(&first, instant(5)).await.unwrap();
    let before = store
        .0
        .object("adoptions/prod/4bf92f3577b34da6a3ce929d0e0e4736.json");
    let Some((catalog, _, _)) = both_published() else {
        return;
    };
    let other = list(&store, catalog);
    let entry = other.record(&first, instant(9)).await.unwrap();
    assert_eq!(entry.adopted_at(), kept(5));
    let again = one.record(&first, instant(12)).await.unwrap();
    assert_eq!(again.adopted_at(), kept(5));
    assert_eq!(
        store
            .0
            .object("adoptions/prod/4bf92f3577b34da6a3ce929d0e0e4736.json"),
        before
    );
    assert_eq!(store.0.keys().len(), 1);
}

#[tokio::test]
async fn ses_6_6_an_object_that_can_be_neither_written_nor_read_fails_the_adoption() {
    let Some((catalog, first, _)) = both_published() else {
        return;
    };
    let store = Shared::default();
    let adoptions = list(&store, catalog);
    MemoryStore::set(&store.0.writes_fail, true);
    let failure = adoptions.record(&first, instant(5)).await;
    assert_eq!(failure, Err(AdoptionFailure::AdoptionListUnavailable));
    MemoryStore::set(&store.0.writes_fail, false);
    MemoryStore::set(&store.0.reads_fail, true);
    assert_eq!(
        adoptions
            .record(&first, instant(6))
            .await
            .unwrap()
            .adopted_at(),
        kept(6)
    );
    let Some((catalog, _, _)) = both_published() else {
        return;
    };
    let other = list(&store, catalog);
    let failure = other.record(&first, instant(7)).await;
    assert_eq!(failure, Err(AdoptionFailure::AdoptionListUnavailable));
    MemoryStore::set(&store.0.reads_fail, false);
    MemoryStore::set(&store.0.writes_fail, true);
    assert_eq!(
        other.record(&first, instant(8)).await.unwrap().adopted_at(),
        kept(6)
    );
    store.0.put(
        "adoptions/prod/00f067aa0ba902b7a3ce929d0e0e4736.json",
        b"{}",
    );
    let Some((catalog, _, second)) = both_published() else {
        return;
    };
    let failure = list(&store, catalog).record(&second, instant(9)).await;
    assert_eq!(failure, Err(AdoptionFailure::AdoptionListUnavailable));
}

#[tokio::test]
async fn ses_4_1_a_publication_is_looked_up_by_manifest_id_and_by_instant() {
    let Some((catalog, first, second)) = both_published() else {
        return;
    };
    let store = Shared::default();
    let adoptions = list(&store, catalog);
    adoptions.record(&first, instant(10)).await.unwrap();
    adoptions.record(&second, instant(20)).await.unwrap();
    let Some((catalog, _, _)) = both_published() else {
        return;
    };
    let restarted = list(&store, catalog);
    let found = restarted
        .by_manifest_id(&first.manifest_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.entry().adopted_at(), kept(10));
    assert_eq!(found.publication().manifest_id(), &first.manifest_id);
    assert_eq!(found.publication().adopted_at(), kept(10));
    assert_eq!(found.publication().catalog(), &first.catalog);
    assert_eq!(found.readable_until(), first.readable_until);
    let unknown = ManifestId::new("0123456789abcdef0123456789abcdef").unwrap();
    assert_eq!(restarted.by_manifest_id(&unknown).await, Ok(None));
    let at = |micros: i128| {
        let restarted = &restarted;
        async move {
            restarted
                .by_instant(kept(micros))
                .await
                .unwrap()
                .map(|found| found.entry().manifest_id().clone())
        }
    };
    assert_eq!(at(9).await, None);
    assert_eq!(at(10).await, Some(first.manifest_id.clone()));
    assert_eq!(at(19).await, Some(first.manifest_id.clone()));
    assert_eq!(at(20).await, Some(second.manifest_id.clone()));
    assert_eq!(at(1_000).await, Some(second.manifest_id.clone()));
}

#[tokio::test]
async fn ses_4_1_between_equal_adopted_at_the_greater_manifest_id_is_taken() {
    let Some((catalog, first, second)) = both_published() else {
        return;
    };
    let store = Shared::default();
    let adoptions = list(&store, catalog);
    adoptions.record(&second, instant(10)).await.unwrap();
    let found = adoptions.by_instant(kept(10)).await.unwrap().unwrap();
    assert_eq!(found.entry().manifest_id(), &second.manifest_id);
    let Some((catalog, _, _)) = both_published() else {
        return;
    };
    list(&store, catalog)
        .record(&first, instant(10))
        .await
        .unwrap();
    let found = adoptions.by_instant(kept(10)).await.unwrap().unwrap();
    assert_eq!(found.entry().manifest_id(), &first.manifest_id);
    assert!(first.manifest_id.as_str() > second.manifest_id.as_str());
}

#[tokio::test]
async fn ses_6_6_a_lookup_reads_the_documents_again_from_mergus() {
    let Some((catalog, first, _)) = both_published() else {
        return;
    };
    let store = Shared::default();
    list(&store, catalog)
        .record(&first, instant(10))
        .await
        .unwrap();
    let unreachable = MemoryCatalog {
        unreachable: true,
        ..MemoryCatalog::default()
    };
    let adoptions = list(&store, unreachable);
    assert_eq!(
        adoptions.by_manifest_id(&first.manifest_id).await,
        Err(AdoptionLookupError::CatalogUnavailable)
    );
    let Some((catalog, _, _)) = both_published() else {
        return;
    };
    catalog.remove(STATE_KEY);
    let adoptions = list(&store, catalog);
    assert_eq!(
        adoptions.by_instant(kept(10)).await,
        Err(AdoptionLookupError::DocumentMissing)
    );
    MemoryStore::set(&store.0.lists_fail, true);
    assert_eq!(
        adoptions.by_instant(kept(10)).await,
        Err(AdoptionLookupError::StorageUnavailable)
    );
    store.0.put(
        "adoptions/prod/0123456789abcdef0123456789abcdef.json",
        br#"{"adopted_at":"x"}"#,
    );
    let unknown = ManifestId::new("0123456789abcdef0123456789abcdef").unwrap();
    assert_eq!(
        adoptions.by_manifest_id(&unknown).await,
        Err(AdoptionLookupError::EntryCorrupt)
    );
}

#[test]
fn ses_6_5_a_reader_sees_the_complete_previous_or_new_publication() {
    let Some((_, first, second)) = both_published() else {
        return;
    };
    let mut first = first;
    first.catalog = accipiter_ports::CatalogDocuments::new(b"first".to_vec(), b"first".to_vec());
    let mut second = second;
    second.catalog = accipiter_ports::CatalogDocuments::new(b"second".to_vec(), b"second".to_vec());
    let publications = Publications::new();
    publications.adopt(first.clone(), kept(1));
    let expected = |id: &ManifestId| {
        if *id == first.manifest_id {
            (&b"first"[..], kept(1))
        } else {
            (&b"second"[..], kept(2))
        }
    };
    std::thread::scope(|scope| {
        let readers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    for _ in 0..2_000 {
                        let state = publications.current();
                        let adopted = state.require().unwrap();
                        let (documents, adopted_at) = expected(adopted.manifest_id());
                        assert_eq!(adopted.catalog().schema(), documents);
                        assert_eq!(adopted.catalog().state(), documents);
                        assert_eq!(adopted.adopted_at(), adopted_at);
                        let offered = publications.offered().unwrap();
                        assert_eq!(expected(&offered.manifest_id).0, offered.catalog.state());
                    }
                })
            })
            .collect();
        for round in 0..2_000 {
            if round % 2 == 0 {
                publications.adopt(second.clone(), kept(2));
            } else {
                publications.adopt(first.clone(), kept(1));
            }
        }
        for reader in readers {
            reader.join().unwrap();
        }
    });
}
