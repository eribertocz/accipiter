//! Adoption at start-up and at each read of the pointer, with the example manifests of Mergus
//! and the conformance models of Menura at their pinned commits (TST-3.5), fetched by
//! `just upstream`. Without them the tests skip with one line, or fail when `CI` is set.

mod doubles;
mod withdrawals;

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{ModelRegistryError, PublicationState, StoreError, TestClock, UtcTimestamp};

use super::*;
use doubles::{
    Audit, Durable, Events, MemoryCatalog, Models, Shared, ToldCache, manifest_id, menura_model,
    mergus_example,
};

/// The keys of the catalog documents the example manifests name: `ducklake:prod` at `42`.
const SCHEMA_KEY: &str = "ducklake%3Aprod/schema/42.json";
const STATE_KEY: &str = "ducklake%3Aprod/state/42.json";

/// The pointer of `prod`.
const POINTER_KEY: &str = "envs/prod/latest";

/// 2025-11-29T12:00:01Z.
const START: i128 = 1_764_417_601_000_000_000;

/// One replica adopting from a catalog in memory.
struct Replica {
    catalog: Shared<MemoryCatalog>,
    durable: Shared<Durable>,
    audit: Arc<Audit>,
    cache: Arc<ToldCache>,
    clock: Arc<TestClock>,
    publications: Arc<Publications>,
    adopter: Adopter<Shared<Durable>, Shared<MemoryCatalog>>,
}

impl Replica {
    fn new(catalog: MemoryCatalog, model: Option<&[u8]>) -> Self {
        Self::with_models(catalog, Models::active(model))
    }

    fn with_models(catalog: MemoryCatalog, models: Models) -> Self {
        let catalog = Shared(Arc::new(catalog));
        let durable = Shared(Arc::new(Durable::default()));
        let audit = Arc::new(Audit::default());
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(START)));
        let publications = Arc::new(Publications::new());
        let list = AdoptionList::new(
            durable.clone(),
            catalog.clone(),
            MergusEnvironment::new("prod").unwrap(),
        );
        let cache = Arc::new(ToldCache::default());
        *cache.catalog.lock().unwrap() = Some(catalog.clone());
        let services = AdoptionServices {
            models: Arc::new(models),
            audit: Arc::clone(&audit) as Arc<dyn AuditTrail>,
            cache: Arc::clone(&cache) as Arc<dyn WithdrawalWatch>,
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
        };
        let adopter = Adopter::new(
            list,
            Arc::clone(&publications),
            Duration::from_secs(30),
            services,
        );
        Self {
            catalog,
            durable,
            audit,
            cache,
            clock,
            publications,
            adopter,
        }
    }

    /// Reads the pointer, now or when due, and returns the events it emitted.
    fn step(&self, when_due: bool) -> Vec<BTreeMap<String, String>> {
        let events = Events::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        tracing::subscriber::with_default(events.clone(), || {
            if when_due {
                runtime.block_on(self.adopter.read_when_due());
            } else {
                runtime.block_on(self.adopter.read());
            }
        });
        events.0.lock().unwrap().clone()
    }

    fn read(&self) -> Vec<BTreeMap<String, String>> {
        self.step(false)
    }

    fn read_when_due(&self) -> Vec<BTreeMap<String, String>> {
        self.step(true)
    }

    fn rejections(&self) -> usize {
        let events = self.audit.events.lock().unwrap();
        let rejected = AuditEvent::System(SystemEvent {
            action: SystemAction::PublicationRejected,
            status: Status::Ok,
        });
        assert!(events.iter().all(|event| *event == rejected));
        events.len()
    }

    fn offered_id(&self) -> Option<String> {
        self.publications
            .manifest_id()
            .map(|id| id.as_str().to_owned())
    }
}

/// Asserts that `events` hold exactly one alarm, `alarm`, with the reason of `failure`.
fn assert_one_alarm(events: &[BTreeMap<String, String>], alarm: &str, failure: AdoptionFailure) {
    let metrics: Vec<_> = events
        .iter()
        .filter(|event| event["target"] == METRIC_TARGET)
        .collect();
    assert_eq!(metrics.len(), 1, "{events:?}");
    assert_eq!(metrics[0]["metric"], "accipiter_alarms_total");
    assert_eq!(metrics[0]["type"], alarm);
    let alarms: Vec<_> = events
        .iter()
        .filter(|event| event.contains_key("alarm"))
        .collect();
    assert_eq!(alarms.len(), 1, "{events:?}");
    assert_eq!(alarms[0]["alarm"], alarm);
    assert_eq!(alarms[0]["reason"], failure.reason());
}

/// Asserts that nothing is offered and the alarm `publication_rejected` was raised once.
fn assert_rejected(
    replica: &Replica,
    events: &[BTreeMap<String, String>],
    failure: AdoptionFailure,
) {
    assert_eq!(replica.publications.state(), PublicationState::None);
    assert_eq!(
        replica.publications.state().require().unwrap_err().text(),
        "ACC_REC_NO_DATA_PUBLICATION"
    );
    assert_one_alarm(events, "publication_rejected", failure);
    assert_eq!(replica.rejections(), 1);
    assert_eq!(replica.durable.keys(), Vec::<String>::new());
}

#[test]
fn ses_6_2_a_valid_manifest_is_adopted_at_start_up() {
    let (Some(manifest), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let replica = Replica::new(MemoryCatalog::published(&manifest, &schema, &state), None);
    replica.clock.advance(Duration::from_nanos(1_500));
    let events = replica.read();
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    let state = replica.publications.state();
    let adopted = state.require().unwrap();
    assert_eq!(
        adopted.manifest_id().as_str(),
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );
    assert_eq!(adopted.catalog().schema(), schema.as_slice());
    assert_eq!(
        adopted.adopted_at(),
        UtcTimestamp::from_unix_nanoseconds(START + 1_000)
    );
    assert_eq!(
        replica.durable.keys(),
        ["adoptions/prod/4bf92f3577b34da6a3ce929d0e0e4736.json"]
    );
    assert_eq!(replica.rejections(), 0);
}

#[test]
fn ses_6_2_an_empty_catalog_accipiter_starts_with_no_publication_and_an_alarm() {
    let replica = Replica::new(MemoryCatalog::default(), None);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::PointerMissing);
}

#[test]
fn ses_6_2_an_invalid_manifest_a_missing_pointer_or_document_lead_to_none_and_an_alarm() {
    let (Some(valid), Some(invalid)) = (
        mergus_example("valid/first_manifest.json"),
        mergus_example("invalid/unknown_level.json"),
    ) else {
        return;
    };
    let replica = Replica::new(MemoryCatalog::published(&invalid, b"{}", b"{}"), None);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::ManifestInvalid);
    let replica = Replica::new(MemoryCatalog::published(&valid, b"{}", b"{}"), None);
    replica.catalog.remove(POINTER_KEY);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::PointerMissing);
    let replica = Replica::new(MemoryCatalog::published(&valid, b"{}", b"{}"), None);
    replica.catalog.remove(STATE_KEY);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::CatalogDocumentMissing);
}

#[test]
fn ses_6_3_a_model_that_breaks_the_state_fails_in_strict_mode() {
    let (Some(manifest), Some([model, _, _]), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
        menura_model("cat-state-other-schema-001"),
    ) else {
        return;
    };
    let catalog = MemoryCatalog::published(&manifest, &schema, &state);
    let replica = Replica::new(catalog, Some(&model));
    let events = replica.read();
    assert_eq!(replica.publications.state(), PublicationState::None);
    assert_one_alarm(&events, "model_incompatible", AdoptionFailure::ModelInvalid);
    assert_eq!(replica.rejections(), 1);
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
    let replica = Replica::new(catalog, Some(&model));
    let events = replica.read();
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    assert!(replica.publications.state().require().is_ok());
}

#[test]
fn ses_6_4_a_new_publication_that_breaks_the_active_model_is_not_adopted() {
    let (Some(first), Some(second), Some([model, schema, state]), Some([_, other, broken])) = (
        mergus_example("valid/first_manifest.json"),
        mergus_example("valid/with_predecessor.json"),
        menura_model("cat-state-valid-001"),
        menura_model("cat-state-other-schema-001"),
    ) else {
        return;
    };
    let replica = Replica::new(
        MemoryCatalog::published(&first, &schema, &state),
        Some(&model),
    );
    replica.read();
    let previous = replica.publications.state();
    assert!(previous.require().is_ok());
    replica.catalog.publish(&second, &other, &broken);
    for _ in 0..2 {
        replica.clock.advance(Duration::from_secs(30));
        let events = replica.read_when_due();
        assert_one_alarm(&events, "model_incompatible", AdoptionFailure::ModelInvalid);
        assert_eq!(replica.publications.state(), previous);
    }
    assert_eq!(replica.rejections(), 2);
    assert_eq!(replica.durable.keys().len(), 1);
    replica.catalog.publish(&second, &schema, &state);
    replica.clock.advance(Duration::from_secs(30));
    let events = replica.read_when_due();
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    assert_eq!(replica.offered_id().unwrap(), manifest_id(&second));
    assert_eq!(replica.durable.keys().len(), 2);
}

#[test]
fn ses_6_4_a_failed_read_keeps_the_previous_publication_and_raises_publication_rejected() {
    let (Some(first), Some(second), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        mergus_example("valid/with_predecessor.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let replica = Replica::new(MemoryCatalog::published(&first, &schema, &state), None);
    replica.read();
    let previous = replica.publications.state();
    replica.catalog.publish(&second, &schema, &state);
    replica.catalog.remove(STATE_KEY);
    let events = replica.read();
    assert_one_alarm(
        &events,
        "publication_rejected",
        AdoptionFailure::CatalogDocumentMissing,
    );
    assert_eq!(replica.publications.state(), previous);
    assert_eq!(replica.rejections(), 1);
}

#[test]
fn ses_6_4_an_entry_that_can_be_neither_written_nor_read_fails_the_adoption() {
    let (Some(manifest), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let replica = Replica::new(MemoryCatalog::published(&manifest, &schema, &state), None);
    replica.durable.fails.store(true, Ordering::SeqCst);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::AdoptionListUnavailable);
    replica.durable.fails.store(false, Ordering::SeqCst);
    let events = replica.read();
    assert_eq!(events, Vec::<BTreeMap<String, String>>::new());
    assert!(replica.publications.state().require().is_ok());
}

#[test]
fn ses_6_4_an_active_model_that_cannot_be_read_raises_publication_rejected() {
    let (Some(manifest), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let unreadable = Models(Mutex::new(Err(ModelRegistryError::Storage(
        StoreError::Unavailable,
    ))));
    let catalog = MemoryCatalog::published(&manifest, &schema, &state);
    let replica = Replica::with_models(catalog, unreadable);
    let events = replica.read();
    assert_rejected(&replica, &events, AdoptionFailure::ActiveModelUnreadable);
}

#[test]
fn ses_6_4_an_audit_log_that_refuses_the_record_leaves_the_alarm() {
    let replica = Replica::new(MemoryCatalog::default(), None);
    replica.audit.refuses.store(true, Ordering::SeqCst);
    let events = replica.read();
    assert_eq!(replica.publications.state(), PublicationState::None);
    assert_one_alarm(
        &events,
        "publication_rejected",
        AdoptionFailure::PointerMissing,
    );
    assert!(
        events
            .iter()
            .any(|event| event.get("event").map(String::as_str) == Some("publication_rejected"))
    );
}

#[test]
fn ses_6_1_the_pointer_is_read_every_poll_interval_by_the_injected_clock() {
    let (Some(manifest), Some([_, schema, state])) = (
        mergus_example("valid/first_manifest.json"),
        menura_model("cat-state-valid-001"),
    ) else {
        return;
    };
    let replica = Replica::new(MemoryCatalog::published(&manifest, &schema, &state), None);
    let reads = || replica.catalog.pointer_reads.load(Ordering::SeqCst);
    replica.read_when_due();
    assert_eq!(reads(), 1);
    let adopted = replica.publications.state();
    replica.clock.advance(Duration::from_secs(29));
    replica.read_when_due();
    assert_eq!(reads(), 1);
    replica.clock.advance(Duration::from_secs(1));
    replica.read_when_due();
    assert_eq!(reads(), 2);
    replica.read_when_due();
    assert_eq!(reads(), 2);
    assert_eq!(replica.publications.state(), adopted);
    assert_eq!(replica.durable.keys().len(), 1);
}
