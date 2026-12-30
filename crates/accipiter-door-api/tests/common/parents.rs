//! What the span of each request says of its parent (REC-3.3), as the subscriber of the program
//! sees it.

use std::fmt;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Metadata, Subscriber};

/// The values of `traceparent` that each span of a request receives, in order.
#[derive(Clone, Default)]
pub struct Parents(Arc<Mutex<Vec<Vec<String>>>>);

impl Parents {
    /// The spans of the requests of this thread from now on, while the guard lives.
    pub fn start() -> (Self, DefaultGuard) {
        let parents = Self::default();
        let guard = tracing::subscriber::set_default(parents.clone());
        (parents, guard)
    }

    /// The values that the span of the last request received.
    pub fn last(&self) -> Vec<String> {
        self.0.lock().unwrap().last().cloned().unwrap()
    }
}

/// The value of `traceparent` among some fields.
#[derive(Default)]
struct Named(Option<String>);

impl Visit for Named {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "traceparent" {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn fmt::Debug) {}
}

impl Subscriber for Parents {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_span() && metadata.name() == "request"
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let mut named = Named::default();
        attributes.record(&mut named);
        let mut spans = self.0.lock().unwrap();
        spans.push(named.0.into_iter().collect());
        Id::from_u64(spans.len() as u64)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut named = Named::default();
        values.record(&mut named);
        let index = usize::try_from(span.into_u64()).unwrap() - 1;
        self.0.lock().unwrap()[index].extend(named.0);
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, _: &Event<'_>) {}

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
