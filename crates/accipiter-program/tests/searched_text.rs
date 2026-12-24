//! DIS-4.6: the text of a search, by text or by value, asked of the real chain of the request
//! path over the Menura conformance model of `request_path`, is in no log, trace, metric, error
//! or object.

#![cfg(test)]
mod common;
mod discover_support;
mod request_path_support;
mod unwatched_support;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use accipiter_contracts::common::Door;
use accipiter_contracts::discover::{DiscoverBody, SearchAnswer, SearchBody, ValueSearchAnswer};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_core::{DiscoverChecked, DiscoverFunction, DiscoverReceived, QueryPath};
use accipiter_ports::{DeclaredFields, DiscoverSettings};
use request_path_support::*;
use serde_json::{Value, json};

/// The field searched by value and its one value.
const REGION: &str = "CUSTOMERS.REGION";
const VALUE: &str = "NORTH";
/// A text the value contains, written as nothing else writes it.
const MATCHING: &str = "nOrTh";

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

/// What `path` answers to the function `searchCatalog` with the body `body`.
fn by_text(path: &QueryPath, body: &Value) -> Result<SearchAnswer, Box<ErrorDocument>> {
    let received = received(path, "searchCatalog");
    let bytes = body.to_string().into_bytes();
    let read = SearchBody::read(&bytes, RequestSizeLimit::DEFAULT);
    let identity = analyst();
    let answer = path.search_catalog(&received, &identity, body.as_object(), None, |catalogs| {
        let (body, ticket, _) = read?;
        let request = catalogs.check_search(&body)?;
        Ok(DiscoverChecked { ticket, request })
    });
    block_on(answer)
}

/// What `path` answers to the function `searchValues` with the text `text`.
fn by_value(path: &QueryPath, text: &str) -> Result<ValueSearchAnswer, Box<ErrorDocument>> {
    let received = received(path, "searchValues");
    let (identity, body) = (analyst(), json!({ "text": text }));
    let answer = path.search_values(&received, &identity, body.as_object(), |searches| {
        Ok(DiscoverChecked {
            ticket: None,
            request: searches.text(text)?,
        })
    });
    block_on(answer)
}

fn received(path: &QueryPath, function: &'static str) -> DiscoverReceived {
    let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    path.received_discover(request_id, Door::Api, DiscoverFunction::new(function))
}

/// The replica under `root`, which searches by value the regions of the model.
fn replica(root: &Path) -> Option<QueryPath> {
    let (model, program) = (conformance_model()?, worker_program()?);
    let settings = DiscoverSettings {
        value_search_fields: DeclaredFields::new(vec![REGION.to_owned()]).unwrap(),
        ..DiscoverSettings::default()
    };
    Some(query_path_with(&model, program, root, settings))
}

/// A search by text that finds something, and four that hold a text no other place may hold.
fn search_by_text(path: &QueryPath) {
    let found = by_text(path, &json!({"text": "amount"})).unwrap();
    assert_ne!(found.matches, []);
    let mut written = String::new();
    for body in [
        json!({"text": "zmarkerz"}),
        json!({"text": "zmarkerz", "cursor": "damaged"}),
        json!({"text": "zmarkerz", "limit": 0}),
        json!({"text": "zmarkerz ".repeat(30)}),
    ] {
        writeln!(written, "{:?}", by_text(path, &body)).unwrap();
    }
    assert_eq!(written.lines().count(), 4);
    assert!(!written.contains("zmarkerz"), "{written}");
}

/// A search by value with a match, and one refused.
fn search_by_value(path: &QueryPath) {
    let found = by_value(path, MATCHING).unwrap();
    let values: Vec<_> = found.matches.iter().map(|one| &one.value).collect();
    assert_eq!(values, [VALUE]);
    let refused = by_value(path, &MATCHING.repeat(50)).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_DIS_SEARCH_TOO_LONG");
    assert!(!format!("{refused:?}").contains(MATCHING), "{refused:?}");
}

/// A search by value whose list fails, over the replica `path` under `root`, whose data nobody
/// read yet.
fn search_by_value_that_fails(path: &QueryPath, root: &Path) {
    let data = root.join("data").join(format!("{MODEL}.duckdb"));
    std::fs::write(data, "damaged").unwrap();
    let failed = by_value(path, MATCHING).unwrap_err();
    assert_eq!(failed.code.as_str(), "ACC_EXD_SOURCE_UNAVAILABLE");
    assert!(!format!("{failed:?}").contains(MATCHING), "{failed:?}");
}

#[test]
fn dis_4_6_a_searched_text_is_only_in_the_sealed_part_of_its_record() {
    let roots = ["searched-text", "searched-text-damaged"].map(fresh_root);
    let [Some(path), Some(damaged)] = [&roots[0], &roots[1]].map(|root| replica(root)) else {
        return;
    };
    // For every thread: the search runs on one of its own. This program has no other test.
    let captured = Everything::default();
    tracing::subscriber::set_global_default(captured.clone()).unwrap();
    search_by_text(&path);
    search_by_value(&path);
    search_by_value_that_fails(&damaged, &roots[1]);
    let logged = captured.0.lock().unwrap().clone();
    for text in ["zmarkerz", MATCHING, VALUE] {
        assert!(!logged.contains(text), "{logged}");
    }
    for (path, content) in roots.iter().flat_map(|root| stored_files(root)) {
        for text in ["zmarkerz", MATCHING] {
            let mut parts = content.windows(text.len());
            let held = parts.any(|part| part == text.as_bytes());
            assert!(!held, "{text} is in {}", path.display());
        }
    }
    let records: Vec<_> = roots.iter().flat_map(|root| end_records(root)).collect();
    let of = |action: &str| {
        let sealed = records.iter().filter(|record| {
            record["asked"]["action"] == action && record.to_string().contains("sealed")
        });
        sealed.count()
    };
    assert_eq!(of("searchCatalog"), 5, "{records:?}");
    // The lists seal what they ask in their start record.
    assert_eq!(of("searchValues"), 3, "{records:?}");
}
