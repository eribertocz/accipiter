//! DIS-4.6: the text of a search, asked of the real chain of the request path over the Menura
//! conformance model of `request_path`, is in no log, trace, metric, error or object.

#![cfg(test)]
mod common;
mod discover_support;
mod request_path_support;
mod unwatched_support;

use std::fmt::Write as _;
use std::sync::Arc;

use accipiter_contracts::common::Door;
use accipiter_contracts::discover::{DiscoverBody, SearchBody};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_core::CatalogAsked;
use request_path_support::*;

/// Every field of every span and event of the program, as text: the logs, the traces and the
/// metrics, which are events too.
#[derive(Clone, Default)]
struct Everything(Arc<std::sync::Mutex<String>>);

impl tracing::field::Visit for Everything {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let mut text = self.0.lock().unwrap();
        writeln!(text, "{field}={value:?}").unwrap();
    }
}

impl tracing::Subscriber for Everything {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::Id {
        span.record(&mut self.clone());
        tracing::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut self.clone());
    }

    fn record_follows_from(&self, _span: &tracing::Id, _follows: &tracing::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _span: &tracing::Id) {}

    fn exit(&self, _span: &tracing::Id) {}
}

#[test]
fn dis_4_6_a_searched_text_is_only_in_the_sealed_part_of_its_record() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = fresh_root("searched-text");
    let path = query_path(&model, program, &root);
    let function = accipiter_core::DiscoverFunction::new("searchCatalog");
    let search = |body: serde_json::Value| {
        let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
        let received = path.received_discover(request_id, Door::Api, function);
        let bytes = body.to_string().into_bytes();
        let read = SearchBody::read(&bytes, RequestSizeLimit::DEFAULT);
        let asked = read.map(|(operation, ticket, members)| CatalogAsked {
            operation,
            ticket,
            languages: None,
            body: Some(members),
        });
        block_on(path.search_catalog(&received, &analyst(), &asked))
    };
    // For every thread: the search runs on one of its own. This program has no other test.
    let captured = Everything::default();
    tracing::subscriber::set_global_default(captured.clone()).unwrap();
    let found = search(serde_json::json!({"text": "amount"})).unwrap();
    assert_ne!(found.matches, []);
    let mut written = String::new();
    for body in [
        serde_json::json!({"text": "zmarkerz"}),
        serde_json::json!({"text": "zmarkerz", "cursor": "damaged"}),
        serde_json::json!({"text": "zmarkerz", "limit": 0}),
        serde_json::json!({"text": "zmarkerz ".repeat(30)}),
    ] {
        writeln!(written, "{:?}", search(body)).unwrap();
    }
    assert_eq!(written.lines().count(), 4);
    assert!(!written.contains("zmarkerz"), "{written}");
    let logged = captured.0.lock().unwrap().clone();
    assert!(!logged.contains("zmarkerz"), "{logged}");
    let files = stored_files(&root);
    for (path, content) in &files {
        let held = content.windows(8).any(|part| part == b"zmarkerz");
        assert!(!held, "{}", path.display());
    }
    let records = end_records(&root);
    let sealed = records.iter().filter(|record| {
        record["asked"]["action"] == "searchCatalog" && record.to_string().contains("sealed")
    });
    assert_eq!(sealed.count(), 5, "{records:?}");
}
