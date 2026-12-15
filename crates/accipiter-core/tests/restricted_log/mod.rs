//! A subscriber that keeps the entries of the restricted technical log (ERR-1.6).

use std::sync::{Arc, Mutex};

use accipiter_contracts::telemetry::RESTRICTED_TARGET;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// One entry: `request_id`, `code` and `detail`.
pub type Entry = (String, String, String);

#[derive(Default)]
struct Fields {
    request_id: String,
    code: String,
    detail: String,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "code" => value.clone_into(&mut self.code),
            "detail" => value.clone_into(&mut self.detail),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "request_id" {
            self.request_id = format!("{value:?}");
        }
    }
}

struct Capture(Arc<Mutex<Vec<Entry>>>);

impl Subscriber for Capture {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if event.metadata().target() == RESTRICTED_TARGET {
            let mut fields = Fields::default();
            event.record(&mut fields);
            self.0
                .lock()
                .unwrap()
                .push((fields.request_id, fields.code, fields.detail));
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// Runs `body` and returns the entries of the restricted log it wrote, with its result.
pub fn capture<T>(body: impl FnOnce() -> T) -> (Vec<Entry>, T) {
    let entries = Arc::new(Mutex::new(Vec::new()));
    let result = tracing::subscriber::with_default(Capture(Arc::clone(&entries)), body);
    let entries = entries.lock().unwrap().clone();
    (entries, result)
}
