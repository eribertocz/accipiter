//! A failed introspection is counted in `accipiter_issuer_failures_total` (IDN-9.3, OPS-5.4).
//!
//! The test runs alone in its binary: no other thread registers the callsite of the metric while
//! the subscriber of the test does not exist yet.

#![cfg(test)]

mod common;
mod introspection_endpoint;

use std::sync::{Arc, Mutex};

use accipiter_identity::TransportFailure;
use common::*;
use introspection_endpoint::*;
use serde_json::json;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// The fields of every event, as `name=value` text.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<Vec<String>>>>);

struct Fields(Vec<String>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push(format!("{}={value:?}", field.name()));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push(format!("{}={value}", field.name()));
    }
}

impl Subscriber for Captured {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields(Vec::new());
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

#[test]
fn idn_9_3_a_failed_introspection_is_counted_by_issuer_and_kind() {
    let (validator, endpoint) = with_endpoint(0);
    let token = company_token(&claims());
    let captured = Captured::default();
    tracing::subscriber::with_default(captured.clone(), || {
        endpoint.answer(json_answer(&json!({"active": false})));
        assert!(check(&validator, &token).is_err());
        endpoint.answer(Answer::Fails(TransportFailure::Connection));
        assert!(check(&validator, &token).is_err());
    });
    let events = captured.0.lock().unwrap().clone();
    assert_eq!(
        events,
        [[
            "metric=accipiter_issuer_failures_total",
            "issuer=company",
            "kind=introspection",
            "value=1"
        ]]
    );
    assert!(!events.concat().concat().contains(&token));
}
