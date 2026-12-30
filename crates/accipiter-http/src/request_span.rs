//! The span of a request, through the `tracing` facade, and the parent that its client names in
//! `traceparent` (REC-3.3). The program turns it into a trace; this crate never names OpenTelemetry
//! (TEC-3.4), and whoever reads the value there checks its form.

use std::future::Future;
use std::pin::Pin;

use accipiter_contracts::common::Door;
use accipiter_core::RequestId;
use axum::http::HeaderMap;
use tracing::instrument::Instrument as _;
use tracing::{Span, field};

use crate::request_count::door_name;

/// The header, and the field of the span, with the context of the client.
const TRACEPARENT: &str = "traceparent";

/// The span of one request, from its headers to the end of its answer.
#[derive(Debug, Clone)]
pub struct RequestSpan(Span);

impl RequestSpan {
    /// The span of the request `request_id` that `door` received with `headers`. Its parent is the
    /// one that the header `traceparent` names, unless there are several.
    #[must_use]
    pub fn new(door: Door, request_id: RequestId, headers: &HeaderMap) -> Self {
        let request_id = request_id.to_string();
        let span = tracing::info_span!(
            "request",
            request_id = request_id.as_str(),
            door = door_name(door),
            traceparent = field::Empty,
        );
        let span = Self(span);
        let mut values = headers.get_all(TRACEPARENT).iter();
        if let (Some(value), None) = (values.next(), values.next())
            && let Ok(value) = value.to_str()
        {
            span.has_parent(value);
        }
        span
    }

    /// The client names the parent of the span in `traceparent`, in place of an earlier one
    /// unless this one is not valid.
    pub fn has_parent(&self, traceparent: &str) {
        self.0.record(TRACEPARENT, traceparent);
    }

    /// Runs `work`, whose events and spans are of this request.
    pub fn around<'a, T>(
        &self,
        work: impl Future<Output = T> + Send + 'a,
    ) -> Pin<Box<dyn Future<Output = T> + Send + 'a>> {
        Box::pin(work.instrument(self.0.clone()))
    }
}

/// Runs `work` in a task of its own, which is still part of the present request: its span ends
/// with the task or with the answer, whichever ends last.
pub fn spawn_in_request(work: impl Future<Output = ()> + Send + 'static) {
    tokio::spawn(work.instrument(Span::current()));
}
