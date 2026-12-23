//! What the cache tells through `tracing`: its metrics and its events.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use accipiter_contracts::telemetry::METRIC_TARGET;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// One event: its fields, by name.
pub type Fields = BTreeMap<String, String>;

/// The events of the thread of the test.
#[derive(Clone, Default)]
pub struct Events(Arc<Mutex<Vec<Fields>>>);

impl Events {
    /// The events so far.
    pub fn all(&self) -> Vec<Fields> {
        self.0.lock().unwrap().clone()
    }

    /// The sum of what `metric` counted for `tier` with `reason`.
    pub fn sum(&self, metric: &str, tier: Option<&str>, reason: Option<&str>) -> u64 {
        let all = self.all();
        let named = all.iter().filter(|event| {
            let label = |name| event.get(name).map(String::as_str);
            label("metric") == Some(metric) && label("tier") == tier && label("reason") == reason
        });
        named
            .map(|event| event["value"].parse::<u64>().unwrap())
            .sum()
    }

    /// The outcomes of the events of `code`, in order.
    pub fn outcomes(&self, code: &str) -> Vec<String> {
        let all = self.all();
        let named = all
            .iter()
            .filter(|event| event.get("code").map(String::as_str) == Some(code));
        named.map(|event| event["outcome"].clone()).collect()
    }
}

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
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == METRIC_TARGET || metadata.target().starts_with("accipiter_cache")
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut reading = Reading(Fields::new());
        event.record(&mut reading);
        self.0.lock().unwrap().push(reading.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}
