//! The metrics of the memory tier (CCH-9), as the events that become them.

#![cfg(test)]

mod cache_support;

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use accipiter_cache::ReplicaCache;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::ResultCache;
use cache_support::replicas::{INTERVAL, World, table};
use cache_support::{MIB, batch, cache, key, store, versions};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// One event: its fields, by name.
type Fields = BTreeMap<String, String>;

/// The events of the thread of the test, metrics and entries of the technical log.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Fields>>>);

struct Reading(Fields);

impl Visit for Reading {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

impl Subscriber for Events {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut reading = Reading(Fields::new());
        event.record(&mut reading);
        let is_metric = event.metadata().target() == METRIC_TARGET;
        assert_eq!(is_metric, reading.0.contains_key("metric"));
        self.0.lock().unwrap().push(reading.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// The events of a cache in which there is one entry, one miss, one hit, one eviction and one
/// result of each reason not to store it.
fn events() -> Vec<Fields> {
    let events = Events::default();
    tracing::subscriber::with_default(events.clone(), || {
        let one = room_for_one();
        let cache = cache(one, one + 100);
        let put = |cache: &ReplicaCache, name: &str, rows| {
            let secret = versions(&[("secret.table", "secret-token")]);
            store(cache, &key(name), secret, &[batch(0, rows)])
        };
        assert!(put(&cache, "too large", 5_000).is_none());
        let secret = key("secret-key");
        drop(cache.find(&secret));
        assert!(put(&cache, "secret-key", 1_000).is_some());
        drop(cache.find(&secret));
        assert!(put(&cache, "another", 1_000).is_some());
        let held = cache.held(&key("another"));
        assert!(held.is_some() && put(&cache, "no room", 900).is_none());
    });
    let seen = events.0.lock().unwrap();
    seen.clone()
}

/// The memory a result of 1 000 rows takes.
fn room_for_one() -> u64 {
    let measured = cache(MIB, 64 * MIB);
    let sales = versions(&[("secret.table", "secret-token")]);
    assert!(store(&measured, &key("secret-key"), sales, &[batch(0, 1_000)]).is_some());
    measured.bytes()
}

/// The values of `metric` with `reason`, in order.
fn values(events: &[Fields], metric: &str, reason: Option<&str>) -> Vec<String> {
    let named = events.iter().filter(|event| {
        event["metric"] == metric && event.get("reason").map(String::as_str) == reason
    });
    named.map(|event| event["value"].clone()).collect()
}

#[test]
fn cch_9_1_lookups_evictions_and_discards_are_counted_by_reason() {
    let events = events();
    let of = |metric: &str, reason| values(&events, &format!("accipiter_cache_{metric}"), reason);
    assert_eq!(of("hits_total", None), ["1"]);
    assert_eq!(of("misses_total", None), ["1"]);
    // No publication was pinned: the version of the entry is not that of a kept one.
    assert_eq!(of("evictions_total", Some("version")), ["1"]);
    assert_eq!(of("discarded_total", Some("too_large")), ["1"]);
    assert_eq!(of("discarded_total", Some("no_room")), ["1"]);
    assert!(of("entries", None).contains(&"1".to_owned()));
    assert!(of("bytes", None).iter().any(|bytes| bytes != "0"));
}

// Covers: behavior/cache.md#24
#[test]
fn cch_9_2_no_metric_names_a_key_or_a_table() {
    let events = events();
    assert_ne!(events, []);
    let text = format!("{events:?}");
    for secret in ["secret", "another", "too large", "no room", "1.0.0"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
fn cch_9_3_the_labels_are_the_tier_and_the_reason_only() {
    for event in events() {
        assert_eq!(event["tier"], "memory");
        for label in event.keys() {
            let known = ["metric", "value", "tier", "reason"];
            assert!(known.contains(&label.as_str()), "{label}");
        }
    }
}

#[test]
fn cch_9_1_a_withdrawal_and_a_purge_are_counted_and_logged_without_what_they_cover() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("secret-key", &[("secret.sales", "1")]);
    replica.store("other", &[("secret.stock", "1")]);
    world.publish('b', &[("secret.sales", "1")]);
    world.catalog.withdraw('b');
    let events = Events::default();
    tracing::subscriber::with_default(events.clone(), || {
        replica.refresh();
        replica.purge(&table("secret.stock")).unwrap();
        replica.durable_fails.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            replica.clock.advance(INTERVAL);
            replica.refresh();
        }
        replica.durable_fails.store(false, Ordering::SeqCst);
        replica.refresh();
    });
    let seen = events.0.lock().unwrap().clone();
    let (metrics, logged): (Vec<_>, Vec<_>) = seen
        .into_iter()
        .partition(|event| event.contains_key("metric"));
    for reason in ["withdrawn", "purge"] {
        let evictions = values(&metrics, "accipiter_cache_evictions_total", Some(reason));
        assert_eq!(evictions, ["1"], "{reason}");
    }
    let said: Vec<&String> = logged
        .iter()
        .map(|event| event.get("code").unwrap_or_else(|| &event["outcome"]))
        .collect();
    // A source that fails says it once, and not at each read.
    let expected = [
        "ACC_CCH_PUBLICATION_WITHDRAWN",
        "ACC_CCH_PURGED",
        "unavailable",
        "recovered",
    ];
    assert_eq!(said, expected);
    let text = format!("{metrics:?}{logged:?}");
    assert!(!text.contains("secret") && !text.contains("bbbb"), "{text}");
}
