//! The span of a request under the context that its client sends in `traceparent` (REC-3.3).

use super::protobuf::{ReceivedSpan, exported_spans};
use super::receiver::{Behavior, Receiver};
use super::*;

const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const SPAN: &str = "00f067aa0ba902b7";

fn traceparent(flags: &str) -> String {
    format!("00-{TRACE}-{SPAN}-{flags}")
}

/// The spans that arrive from what `emit` does, in the order in which they end. No signal
/// carries the field of the client.
fn spans_of(emit: impl FnOnce()) -> Vec<ReceivedSpan> {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), emit);
    telemetry.flush();
    let requests = receiver.on(TRACES_PATH);
    telemetry.shutdown();
    for request in receiver.received() {
        assert!(!contains(&request.body, "traceparent"));
    }
    let spans = requests
        .iter()
        .flat_map(|request| exported_spans(&request.body));
    spans.collect()
}

/// A request whose door learns `values` one after the other, with a span and a log record in it.
fn request(values: &[&str]) {
    let span = tracing::info_span!(
        "request",
        request_id = REQUEST_ID,
        traceparent = tracing::field::Empty
    );
    for value in values {
        span.record("traceparent", *value);
    }
    let _entered = span.enter();
    tracing::warn!(code = "ACC_INTERNAL");
    let _child = tracing::info_span!("child").entered();
}

#[test]
fn rec_3_3_the_context_of_the_client_is_the_parent_of_the_request_whatever_its_flags() {
    for flags in ["01", "00"] {
        let spans = spans_of(|| request(&[&traceparent(flags)]));
        let [child, request] = spans.as_slice() else {
            panic!("{spans:?}");
        };
        assert_eq!(
            (request.name.as_str(), child.name.as_str()),
            ("request", "child")
        );
        assert_eq!(
            (request.trace.as_str(), request.parent.as_str()),
            (TRACE, SPAN)
        );
        assert_eq!((child.trace.as_str(), &child.parent), (TRACE, &request.id));
        assert_eq!(
            request.times,
            (1_800_000_000_000_000_000, 1_800_000_000_000_000_000)
        );
    }
}

#[test]
fn rec_3_3_a_value_without_the_form_is_ignored() {
    for values in [&[][..], &["00-nothing-01"], &["SELECT amount FROM sales"]] {
        let spans = spans_of(|| request(values));
        let [child, request] = spans.as_slice() else {
            panic!("{spans:?}");
        };
        assert_eq!(request.parent, "");
        assert_ne!(request.trace, TRACE);
        assert_eq!((&child.trace, &child.parent), (&request.trace, &request.id));
    }
}

#[test]
fn mcp_2_6_the_last_valid_value_names_the_parent() {
    let header = traceparent("01").replace(TRACE, "0af7651916cd43dd8448eb211c80319c");
    let meta = traceparent("01");
    let spans = spans_of(|| request(&[&header, &meta]));
    assert_eq!(spans[1].trace, TRACE);
    let spans = spans_of(|| request(&[&meta, "not a context"]));
    assert_eq!(spans[1].trace, TRACE);
}
