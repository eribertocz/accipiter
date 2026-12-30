//! The requests that a door counts (OPS-5.4), as the subscriber of the program sees them.

use std::fmt;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Metadata, Subscriber};

/// The lane and the outcome of each request counted, in order.
#[derive(Clone, Default)]
pub struct Counts(Arc<Mutex<Vec<(String, String)>>>);

impl Counts {
    /// The requests counted on this thread from now on, while the guard lives.
    pub fn start() -> (Self, DefaultGuard) {
        let counts = Self::default();
        let guard = tracing::subscriber::set_default(counts.clone());
        (counts, guard)
    }

    /// The lane and the outcome of each request counted so far.
    pub fn seen(&self) -> Vec<(String, String)> {
        self.0.lock().unwrap().clone()
    }

    /// The outcome of each request counted so far.
    pub fn outcomes(&self) -> Vec<String> {
        self.seen()
            .into_iter()
            .map(|(_, outcome)| outcome)
            .collect()
    }
}

/// The labels of one observation.
#[derive(Default)]
struct Labels {
    metric: String,
    lane: String,
    outcome: String,
}

impl Visit for Labels {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "metric" => value.clone_into(&mut self.metric),
            "lane" => value.clone_into(&mut self.lane),
            "outcome" => value.clone_into(&mut self.outcome),
            _ => {}
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn fmt::Debug) {}
}

impl Subscriber for Counts {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut labels = Labels::default();
        event.record(&mut labels);
        if labels.metric == "accipiter_requests_total" {
            self.0.lock().unwrap().push((labels.lane, labels.outcome));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
