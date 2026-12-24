//! What the adoption does with the withdrawn publications: SES-6.8 and CCH-6.4.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_ports::{AuditEvent, CurrentPublication, ManifestId, PublicationState, Withdrawal};

use super::doubles::{MARKERS, MemoryCatalog, manifest_id, menura_model, mergus_example};
use super::{AdoptionFailure, Replica, assert_one_alarm};

/// Two publications, and the documents both of them name.
struct Publications {
    first: Vec<u8>,
    second: Vec<u8>,
    schema: Vec<u8>,
    state: Vec<u8>,
}

impl Publications {
    /// The examples; `None` when they were not fetched.
    fn examples() -> Option<Self> {
        let [_, schema, state] = menura_model("cat-state-valid-001")?;
        Some(Self {
            first: mergus_example("valid/first_manifest.json")?,
            second: mergus_example("valid/with_predecessor.json")?,
            schema,
            state,
        })
    }

    fn publish_first(&self, catalog: &MemoryCatalog) {
        catalog.publish(&self.first, &self.schema, &self.state);
    }

    /// Mergus withdraws the first and then moves the pointer to the second.
    fn replace_first(&self, catalog: &MemoryCatalog) {
        catalog.withdraw(&manifest_id(&self.first));
        catalog.publish(&self.second, &self.schema, &self.state);
    }

    /// A replica that offers the first.
    fn offered(&self) -> Replica {
        let replica = Replica::new(MemoryCatalog::default(), None);
        self.publish_first(&replica.catalog);
        assert_eq!(replica.read(), []);
        assert_eq!(replica.offered_id(), Some(manifest_id(&self.first)));
        replica
    }
}

/// The type of each alarm of `events`.
fn alarms(events: &[BTreeMap<String, String>]) -> Vec<&str> {
    let alarms = events.iter().filter_map(|event| event.get("alarm"));
    alarms.map(String::as_str).collect()
}

fn id(text: &str) -> ManifestId {
    ManifestId::new(text).unwrap()
}

#[test]
fn ses_6_8_a_pointer_that_left_a_withdrawn_publication_is_read_with_its_marker() {
    let Some(examples) = Publications::examples().map(std::sync::Arc::new) else {
        return;
    };
    for moment in 0..3 {
        let replica = examples.offered();
        let moved = std::sync::Arc::clone(&examples);
        let replace = move |catalog: &MemoryCatalog| moved.replace_first(catalog);
        match moment {
            0 => replace(&replica.catalog),
            1 => *replica.cache.before.lock().unwrap() = Some(Box::new(replace)),
            _ => *replica.cache.after.lock().unwrap() = Some(Box::new(replace)),
        }
        let (first, second) = (manifest_id(&examples.first), manifest_id(&examples.second));
        for _ in 0..2 {
            replica.read();
            let is_known = replica.publications.is_withdrawn(&id(&first));
            assert!(
                is_known || replica.offered_id().as_ref() != Some(&second),
                "the second is offered without the marker of the first, moment {moment}"
            );
        }
        assert_eq!(replica.offered_id(), Some(second));
        assert!(replica.publications.is_withdrawn(&id(&first)));
        assert_eq!(replica.rejections(), 0);
    }
}

// Covers: behavior/session/publications.md#3
#[test]
fn ses_6_8_the_one_offered_stops_being_offered_until_another_is_adopted() {
    let Some(examples) = Publications::examples() else {
        return;
    };
    let replica = examples.offered();
    replica.catalog.withdraw(&manifest_id(&examples.first));
    for _ in 0..2 {
        assert_eq!(alarms(&replica.read()), ["publication_withdrawn"]);
        assert_eq!(replica.publications.current(), PublicationState::None);
    }
    replica.cache.fails.store(true, Ordering::SeqCst);
    let events = replica.read();
    let both = ["publication_rejected", "publication_withdrawn"];
    assert_eq!(alarms(&events), both, "the last markers read still count");
    replica.cache.fails.store(false, Ordering::SeqCst);
    examples.replace_first(&replica.catalog);
    assert_eq!(replica.read(), []);
    let second = manifest_id(&examples.second);
    assert_eq!(replica.offered_id(), Some(second));
    assert_eq!(replica.rejections(), 1);
}

#[test]
fn ses_6_8_a_pointer_that_names_a_withdrawn_publication_changes_nothing_and_raises_its_alarm() {
    let Some(examples) = Publications::examples() else {
        return;
    };
    let replica = examples.offered();
    let second = manifest_id(&examples.second);
    replica.catalog.withdraw(&second);
    assert_eq!(replica.read(), []);
    let catalog = &replica.catalog;
    catalog.publish(&examples.second, &examples.schema, &examples.state);
    assert_eq!(alarms(&replica.read()), ["publication_withdrawn"]);
    assert_eq!(replica.offered_id(), Some(manifest_id(&examples.first)));
    assert_eq!(replica.rejections(), 0);
    assert_eq!(replica.durable.keys().len(), 1);
    catalog.remove(&format!("{MARKERS}/{second}.json"));
    assert_eq!(replica.read(), []);
    assert_eq!(replica.offered_id(), Some(second));
}

#[test]
fn ses_6_8_nothing_is_adopted_while_the_markers_cannot_be_listed() {
    let Some(examples) = Publications::examples() else {
        return;
    };
    let replica = examples.offered();
    let catalog = &replica.catalog;
    catalog.publish(&examples.second, &examples.schema, &examples.state);
    replica.cache.fails.store(true, Ordering::SeqCst);
    replica.clock.advance(Duration::from_secs(30));
    let events = replica.read_when_due();
    assert_one_alarm(
        &events,
        "publication_rejected",
        AdoptionFailure::MarkersUnread,
    );
    assert_eq!(replica.offered_id(), Some(manifest_id(&examples.first)));
    assert_eq!(replica.rejections(), 1);
    replica.cache.fails.store(false, Ordering::SeqCst);
    replica.read();
    assert_eq!(replica.offered_id(), Some(manifest_id(&examples.second)));
}

#[test]
fn ses_6_8_the_markers_count_also_when_the_pointer_cannot_be_read() {
    let Some(examples) = Publications::examples() else {
        return;
    };
    let replica = examples.offered();
    replica.catalog.withdraw(&manifest_id(&examples.first));
    replica.catalog.remove(super::POINTER_KEY);
    let events = replica.read();
    let both = ["publication_rejected", "publication_withdrawn"];
    assert_eq!(alarms(&events), both);
    assert_eq!(replica.publications.current(), PublicationState::None);
}

#[test]
fn cch_6_4_a_withdrawal_is_recorded_even_when_the_pointer_cannot_be_read() {
    let replica = Replica::new(MemoryCatalog::default(), None);
    let withdrawal = Withdrawal {
        manifest_id: id(&"a".repeat(32)),
        removed: 3,
    };
    replica
        .cache
        .withdrawn
        .lock()
        .unwrap()
        .push(withdrawal.clone());
    replica.read();
    let recorded = AuditEvent::PublicationWithdrawn(withdrawal);
    assert_eq!(replica.audit.events.lock().unwrap()[0], recorded);
    replica.read();
    let events = replica.audit.events.lock().unwrap();
    assert_eq!(events.iter().filter(|event| **event == recorded).count(), 1);
}
