use std::fmt;
use std::sync::Arc;

use axum::body::Bytes;
use axum::http::StatusCode;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::*;
use crate::answer_stream::AnswerStream;
use crate::responses::{bare, bare_error, internal};

/// Keeps the door, the lane and the outcome of each request counted.
#[derive(Clone, Default)]
struct Counted(Arc<Mutex<Vec<[String; 3]>>>);

/// The labels of one count.
#[derive(Default)]
struct Labels([String; 3]);

impl Visit for Labels {
    fn record_str(&mut self, field: &Field, value: &str) {
        let names = ["door", "lane", "outcome"];
        if let Some(at) = names.iter().position(|name| *name == field.name()) {
            self.0[at] = value.to_owned();
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn fmt::Debug) {}
}

impl Subscriber for Counted {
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
        self.0.lock().unwrap().push(labels.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// What `work` counts, without the door.
fn counted(work: impl FnOnce()) -> Vec<[String; 2]> {
    let counted = Counted::default();
    tracing::subscriber::with_default(counted.clone(), work);
    let counts = counted.0.lock().unwrap().clone();
    counts
        .into_iter()
        .map(|[door, lane, outcome]| {
            assert_eq!(door, "mcp");
            [lane, outcome]
        })
        .collect()
}

fn count() -> RequestCount {
    let count = RequestCount::new(Door::Mcp);
    count.processed();
    count
}

fn row(lane: &str, outcome: &str) -> Vec<[String; 2]> {
    vec![[lane.to_owned(), outcome.to_owned()]]
}

#[test]
fn ops_5_4_the_lane_is_the_last_known_and_none_before_the_identity() {
    let answered = |lanes: &[&str]| {
        counted(|| {
            let count = count();
            for lane in lanes {
                count.in_lane(Lane::new((*lane).to_owned()));
            }
            count.answered(&mut bare(StatusCode::OK));
        })
    };
    assert_eq!(answered(&[]), row("none", "ok"));
    assert_eq!(answered(&["screen"]), row("screen", "ok"));
    assert_eq!(answered(&["screen", "emergency"]), row("emergency", "ok"));
}

#[test]
fn ops_5_4_the_outcome_is_ok_or_the_class_of_the_error() {
    let answered = |mut response: Response| counted(|| count().answered(&mut response));
    assert_eq!(answered(internal()), row("none", "internal"));
    let refused = bare_error(StatusCode::BAD_REQUEST, ErrorClass::InvalidRequest);
    assert_eq!(answered(refused), row("none", "invalid_request"));
}

#[test]
fn ops_5_4_a_streamed_answer_counts_when_it_ends_with_the_class_of_its_end() {
    for (class, outcome) in [(None, "ok"), (Some(ErrorClass::Timeout), "timeout")] {
        let counts = counted(|| {
            let (stream, mut response) = AnswerStream::new("text/plain");
            count().answered(&mut response);
            stream.push(Bytes::from_static(b"a"));
            stream.end(Bytes::from_static(b"b"), class);
        });
        assert_eq!(counts, row("none", outcome));
    }
    let headers_only = counted(|| {
        let (stream, mut response) = AnswerStream::new("text/plain");
        count().answered(&mut response);
        assert!(!stream.is_abandoned());
        std::mem::forget(stream);
    });
    assert_eq!(headers_only, Vec::<[String; 2]>::new());
    let ended_first = counted(|| {
        let (stream, mut response) = AnswerStream::new("text/plain");
        stream.cut(ErrorClass::Unavailable);
        count().answered(&mut response);
    });
    assert_eq!(ended_first, row("none", "unavailable"));
}

#[test]
fn ops_5_4_a_client_that_leaves_counts_once() {
    assert_eq!(counted(|| drop(count())), row("none", "cancelled"));
    let counts = counted(|| {
        let (stream, mut response) = AnswerStream::new("text/plain");
        count().answered(&mut response);
        drop(response);
        drop(stream);
    });
    assert_eq!(counts, row("none", "cancelled"));
}

#[test]
fn api_2_12_a_request_that_never_arrived_whole_is_not_counted() {
    let counts = counted(|| drop(RequestCount::new(Door::Mcp)));
    assert_eq!(counts, Vec::<[String; 2]>::new());
}
