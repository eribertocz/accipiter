//! Registering and listing models (ADM-3.1 to ADM-3.3), no deletion (ADM-3.9) and the state
//! without an active model (ADM-3.10), over a test implementation of the storage interface with
//! the conformance models of Menura (TST-3.5). Without them the tests skip with one line, or
//! fail when `CI` is set.

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_ports::{
    ActiveModelState, ModelRegistry, ModelRegistryError, ModelStatus, PublicationState,
    Registration, TestClock, UtcTimestamp,
};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use common::{NOW, Shared, administrator, block_on, model, publication};

/// A model valid against the publication of `cat-state-valid-001`.
const FIRST: &str = "cat-state-valid-001";
const SECOND: &str = "cat-state-period-001";
const THIRD: &str = "cat-state-repeated-period-001";

fn registry(store: &Shared, clock: &Arc<TestClock>) -> DurableModelRegistry<Shared> {
    DurableModelRegistry::new(store.clone(), clock.clone(), SecondApprover::NotRequired)
}

fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)))
}

#[test]
fn adm_3_1_a_model_that_does_not_validate_is_not_registered() {
    let (Some(invalid), Some(publication)) = (model("e0-read-unparsable-001"), publication(FIRST))
    else {
        return;
    };
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let error = block_on(registry.register(invalid, None, &publication, &alice)).unwrap_err();
    assert!(
        matches!(&error, ModelRegistryError::Invalid(diagnostics) if !diagnostics.is_empty()),
        "{error:?}"
    );
    assert!(
        error
            .diagnostics()
            .iter()
            .all(|diagnostic| !diagnostic.code.is_empty() && !diagnostic.message.is_empty()),
        "{error:?}"
    );
    assert_eq!(error.code().text(), "ACC_ADM_MODEL_INVALID");
    assert_eq!(store.0.keys(), Vec::<String>::new());
}

#[test]
fn adm_3_1_without_an_adopted_publication_nothing_is_registered() {
    let Some(content) = model(FIRST) else {
        return;
    };
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let error =
        block_on(registry.register(content, None, &PublicationState::None, &alice)).unwrap_err();
    assert_eq!(error, ModelRegistryError::NoDataPublication);
    assert_eq!(error.code().text(), "ACC_REC_NO_DATA_PUBLICATION");
    assert_eq!(store.0.keys(), Vec::<String>::new());
}

#[test]
fn adm_3_1_the_registered_copy_is_immutable() {
    let (Some(mut content), Some(publication)) = (model(FIRST), publication(FIRST)) else {
        return;
    };
    let original = content.clone();
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let registered = block_on(registry.register(content.clone(), None, &publication, &alice));
    let version = registered.unwrap().entry().version.clone();
    content.extend_from_slice(b"\n# changed after registering\n");
    let copy = format!("models/versions/{version}/model");
    assert_eq!(store.0.bytes(&copy), Some(original.clone()));
    block_on(registry.activate(&version, &publication, &alice)).unwrap();
    let active = block_on(registry.active()).unwrap();
    assert_eq!(active.require().unwrap().content(), original);
}

#[test]
fn adm_3_2_the_same_content_registered_twice_gives_the_same_version() {
    let (Some(content), Some(publication)) = (model(FIRST), publication(FIRST)) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let registry = registry(&store, &clock);
    let alice = administrator("company", "alice");
    let bob = administrator("company", "bob");
    let first =
        block_on(registry.register(content.clone(), Some("v1".to_owned()), &publication, &alice))
            .unwrap();
    clock.advance(Duration::from_secs(60));
    let second =
        block_on(registry.register(content, Some("v2".to_owned()), &publication, &bob)).unwrap();
    let Registration::Created(created) = first else {
        panic!("{first:?}");
    };
    assert_eq!(created.version.as_str().len(), 64);
    assert_eq!(second, Registration::AlreadyRegistered(created));
    assert_eq!(second.entry().label.as_deref(), Some("v1"));
    assert_eq!(second.entry().registered_by, alice);
}

#[test]
fn adm_3_2_the_same_hash_with_other_bytes_keeps_the_first_copy() {
    let (Some(content), Some(publication)) = (model(FIRST), publication(FIRST)) else {
        return;
    };
    let mut commented = content.clone();
    commented.extend_from_slice(b"\n# the same model with a comment\n");
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let first = block_on(registry.register(content.clone(), None, &publication, &alice)).unwrap();
    let second = block_on(registry.register(commented, None, &publication, &alice)).unwrap();
    let version = &first.entry().version;
    assert!(
        matches!(second, Registration::AlreadyRegistered(ref entry) if &entry.version == version)
    );
    let copy = format!("models/versions/{version}/model");
    assert_eq!(store.0.bytes(&copy), Some(content));
}

#[test]
fn adm_3_3_an_entry_has_every_field() {
    let (Some(content), Some(publication)) = (model(FIRST), publication(FIRST)) else {
        return;
    };
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let registered =
        block_on(registry.register(content, Some("v1".to_owned()), &publication, &alice)).unwrap();
    let entry = block_on(registry.entry(&registered.entry().version, &alice)).unwrap();
    assert_eq!(&entry, registered.entry());
    assert_eq!(entry.label.as_deref(), Some("v1"));
    assert_eq!(
        entry.registered_at,
        UtcTimestamp::from_unix_nanoseconds(NOW)
    );
    assert_eq!(entry.registered_by.menura_subject(), "company:alice");
    assert_eq!(entry.status, ModelStatus::Registered);
    assert_eq!(entry.proposed_by, None);
    assert_eq!(entry.approved_by, None);
    assert_eq!(entry.activations, []);
    let unlabeled =
        block_on(registry.register(model(SECOND).unwrap(), None, &publication, &alice)).unwrap();
    assert_eq!(unlabeled.entry().label, None);
}

#[test]
fn adm_3_3_the_list_is_ordered_newest_registration_first() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let registry = registry(&store, &clock);
    let alice = administrator("company", "alice");
    let mut versions = Vec::new();
    for name in [SECOND, FIRST, THIRD] {
        let registered =
            block_on(registry.register(model(name).unwrap(), None, &publication, &alice)).unwrap();
        versions.push(registered.entry().version.clone());
        clock.advance(Duration::from_secs(1));
    }
    versions.reverse();
    let listed: Vec<_> = block_on(registry.list(&alice))
        .unwrap()
        .into_iter()
        .map(|entry| entry.version)
        .collect();
    assert_eq!(listed, versions);
}

#[test]
fn adm_3_3_status_and_activations_follow_the_history() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let registry = registry(&store, &clock);
    let alice = administrator("company", "alice");
    let bob = administrator("company", "bob");
    let register = |name| {
        block_on(registry.register(model(name).unwrap(), None, &publication, &alice))
            .unwrap()
            .entry()
            .version
            .clone()
    };
    let (first, second, third) = (register(FIRST), register(SECOND), register(THIRD));
    block_on(registry.activate(&first, &publication, &alice)).unwrap();
    clock.advance(Duration::from_secs(10));
    let activated = block_on(registry.activate(&second, &publication, &bob)).unwrap();
    let previous = block_on(registry.entry(&first, &alice)).unwrap();
    let never = block_on(registry.entry(&third, &alice)).unwrap();
    assert_eq!(activated.status, ModelStatus::Active);
    assert_eq!(previous.status, ModelStatus::Previous);
    assert_eq!(never.status, ModelStatus::Registered);
    let switched_at = UtcTimestamp::from_unix_nanoseconds(NOW + 10_000_000_000);
    assert_eq!(previous.activations.len(), 1);
    assert_eq!(
        previous.activations[0].activated_at,
        UtcTimestamp::from_unix_nanoseconds(NOW)
    );
    assert_eq!(previous.activations[0].activated_by, alice);
    assert_eq!(previous.activations[0].deactivated_at, Some(switched_at));
    assert_eq!(activated.activations.len(), 1);
    assert_eq!(activated.activations[0].activated_at, switched_at);
    assert_eq!(activated.activations[0].activated_by, bob);
    assert_eq!(activated.activations[0].deactivated_at, None);
}

#[test]
fn adm_3_9_no_object_of_the_registry_is_ever_deleted() {
    let Some(publication) = publication(FIRST) else {
        return;
    };
    let store = Shared::default();
    let clock = clock();
    let registry = registry(&store, &clock);
    let alice = administrator("company", "alice");
    let bob = administrator("company", "bob");
    let mut seen = Vec::new();
    let mut keep = |keys: Vec<String>| {
        assert!(
            seen.iter().all(|key| keys.contains(key)),
            "{seen:?} {keys:?}"
        );
        seen = keys;
    };
    let mut versions = Vec::new();
    for name in [FIRST, SECOND] {
        let registered =
            block_on(registry.register(model(name).unwrap(), None, &publication, &alice)).unwrap();
        versions.push(registered.entry().version.clone());
        keep(store.0.keys());
    }
    for version in versions.iter().chain(&versions) {
        block_on(registry.propose(version, &alice)).unwrap();
        keep(store.0.keys());
        block_on(registry.approve(version, &bob)).unwrap();
        keep(store.0.keys());
        block_on(registry.activate(version, &publication, &alice)).unwrap();
        keep(store.0.keys());
        clock.advance(Duration::from_secs(1));
    }
    assert_eq!(block_on(registry.list(&alice)).unwrap().len(), 2);
}

#[test]
fn adm_3_10_without_an_activation_the_active_model_is_none() {
    let store = Shared::default();
    let registry = registry(&store, &clock());
    let state = block_on(registry.active()).unwrap();
    assert_eq!(state, ActiveModelState::None);
    assert_eq!(
        state.require().unwrap_err().text(),
        "ACC_REC_NO_ACTIVE_MODEL"
    );
}

#[test]
fn ops_2_a_failing_durable_place_is_reported_with_its_code() {
    let store = Shared::default();
    store.0.down.store(true, Ordering::SeqCst);
    let registry = registry(&store, &clock());
    let alice = administrator("company", "alice");
    let error = block_on(registry.list(&alice)).unwrap_err();
    assert_eq!(error.code().text(), "ACC_OPS_STORAGE_UNAVAILABLE");
    let error = block_on(registry.active()).unwrap_err();
    assert_eq!(error.code().text(), "ACC_OPS_STORAGE_UNAVAILABLE");
}
