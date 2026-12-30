//! The `tracing` subscriber of the program: it turns the spans and events the other crates
//! emit into OTLP traces, logs and metrics, and the entries of the restricted technical log into
//! lines on standard error (OPS-5.1, OPS-5.3, OPS-5.4).
//!
//! An event of the target [`METRIC_TARGET`] is a metric observation, one of the target
//! [`RESTRICTED_TARGET`] an entry of the restricted log, and any other event a log record. A
//! span or a log record is exported only with a valid `request_id`, its own or that of an
//! enclosing span (OPS-5.1), and only with the fields of the allowed keys (OPS-5.2).
//!
//! The span of a request has the remote parent that its client names in `traceparent`, whenever the
//! door learns it before the span has a child or a log record (REC-3.3).
//!
//! The times of a span and of the restricted technical log come from the injected clock (ENG-4.2);
//! those of the metrics and the log records are the ones `opentelemetry_sdk` stamps.

use std::sync::Arc;
use std::time::SystemTime;

use accipiter_contracts::telemetry::{METRIC_TARGET, RESTRICTED_TARGET};
use accipiter_core::{Clock, RequestId};
use opentelemetry::Context;
use opentelemetry::logs::{AnyValue, LogRecord as _, Logger as _, Severity};
use opentelemetry::trace::{Span as _, SpanContext, TraceContextExt as _, Tracer as _};
use opentelemetry_sdk::logs::SdkLogger;
use opentelemetry_sdk::trace::SdkTracer;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::{Interest, Subscriber};
use tracing::{Event, Level, Metadata};

use super::fields::{ALLOWED_KEYS, Fields, METRIC_KEYS, RESTRICTED_KEYS};
use super::metrics::{Instruments, observation};
use super::restricted::{RestrictedEntry, RestrictedLog};
use super::spans::{Exported, SpanRecord, SpanTable};
use super::time::system_time;
use super::trace_context::{RemoteParent, TRACEPARENT};

/// Where the general stream goes, when `telemetry.otlp_endpoint` is set.
#[derive(Debug)]
pub struct Destinations {
    /// The tracer of the spans.
    pub tracer: SdkTracer,
    /// The logger of the log records.
    pub logger: SdkLogger,
    /// The instruments of the metrics.
    pub instruments: Instruments,
}

/// The subscriber the program installs.
pub struct TelemetrySubscriber {
    destinations: Option<Destinations>,
    restricted: RestrictedLog,
    clock: Arc<dyn Clock>,
    spans: SpanTable,
}

impl std::fmt::Debug for TelemetrySubscriber {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TelemetrySubscriber")
            .field("destinations", &self.destinations)
            .finish_non_exhaustive()
    }
}

/// Whether `metadata` belongs to a crate of Accipiter: the spans and events of the libraries
/// it uses are never read.
fn is_accipiter(metadata: &Metadata<'_>) -> bool {
    metadata.target().starts_with("accipiter")
}

/// Whether `fields` carry a valid `request_id`.
fn has_request_id(fields: &Fields) -> bool {
    fields
        .text("request_id")
        .is_some_and(|text| RequestId::parse(text).is_ok())
}

/// The severity of `level`.
const fn severity(level: Level) -> Severity {
    match level {
        Level::TRACE => Severity::Trace,
        Level::DEBUG => Severity::Debug,
        Level::INFO => Severity::Info,
        Level::WARN => Severity::Warn,
        Level::ERROR => Severity::Error,
    }
}

/// The OpenTelemetry context whose parent is `parent`, if any.
fn parent_context(parent: Option<SpanContext>) -> Context {
    parent.map_or_else(Context::new, |parent| {
        Context::new().with_remote_span_context(parent)
    })
}

impl TelemetrySubscriber {
    /// A subscriber that writes the restricted log to `restricted` and, with `destinations`,
    /// exports the general stream, whose spans have the time of `clock`.
    pub fn new(
        destinations: Option<Destinations>,
        restricted: RestrictedLog,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            destinations,
            restricted,
            clock,
            spans: SpanTable::default(),
        }
    }

    /// The parent of a new span or of an event: the one given, or the current span.
    fn parent_of(&self, explicit: Option<&Id>, contextual: bool) -> Option<u64> {
        match explicit {
            Some(parent) => Some(parent.into_u64()),
            None if contextual => self.spans.current(),
            None => None,
        }
    }

    /// The fields of the span `parent`, if it is alive.
    fn fields_of(&self, parent: Option<u64>) -> Fields {
        parent
            .and_then(|parent| self.spans.with(parent, |record| record.fields.clone()))
            .unwrap_or_else(|| Fields::accepting(&ALLOWED_KEYS))
    }

    /// The context of the span exported for the span `parent`, which exists from here on.
    fn context_of(&self, parent: Option<u64>) -> Option<SpanContext> {
        let context = |record: &mut SpanRecord| {
            self.open(record);
            match &record.exported {
                Some(Exported::Open { context, .. }) => Some(context.clone()),
                Some(Exported::Waiting { .. }) | None => None,
            }
        };
        self.spans.with(parent?, context).flatten()
    }

    /// The time of the injected clock.
    fn now(&self) -> Option<SystemTime> {
        system_time(self.clock.now_utc())
    }

    /// Makes the exported span of `record` exist, if it has one that does not yet.
    fn open(&self, record: &mut SpanRecord) {
        let Some(Exported::Waiting {
            name,
            started,
            parent,
        }) = &record.exported
        else {
            return;
        };
        let Some(destinations) = &self.destinations else {
            return;
        };
        let mut builder = destinations
            .tracer
            .span_builder(*name)
            .with_attributes(record.fields.attributes());
        builder.start_time = *started;
        let context = parent_context(parent.clone());
        let span = Box::new(destinations.tracer.build_with_context(builder, &context));
        let context = span.span_context().clone();
        record.exported = Some(Exported::Open { span, context });
    }

    /// Exports `fields` as a log record of `level`, within the span context `context`.
    fn emit_log(&self, level: Level, fields: &Fields, context: Option<&SpanContext>) {
        let Some(destinations) = &self.destinations else {
            return;
        };
        if !has_request_id(fields) {
            return;
        }
        let mut record = destinations.logger.create_log_record();
        record.set_severity_number(severity(level));
        record.set_severity_text(level.as_str());
        if let Some(code) = fields.text("code") {
            record.set_body(AnyValue::from(code.to_owned()));
        }
        for (key, value) in fields.log_attributes() {
            record.add_attribute(key, value);
        }
        if let Some(context) = context {
            record.set_trace_context(
                context.trace_id(),
                context.span_id(),
                Some(context.trace_flags()),
            );
        }
        destinations.logger.emit(record);
    }

    fn record_metric(&self, event: &Event<'_>) {
        let mut fields = Fields::accepting(&METRIC_KEYS);
        event.record(&mut fields);
        if let (Some(destinations), Some(observation)) = (&self.destinations, observation(&fields))
        {
            destinations.instruments.record(&observation);
        }
    }

    fn record_restricted(&self, event: &Event<'_>, parent: &Fields) {
        let mut fields = Fields::accepting(&RESTRICTED_KEYS);
        event.record(&mut fields);
        if fields.get("request_id").is_none() {
            fields.inherit_only(parent, "request_id");
        }
        if let Some(entry) = RestrictedEntry::of(&fields) {
            self.restricted.write(&entry);
        }
    }
}

impl Subscriber for TelemetrySubscriber {
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if is_accipiter(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        is_accipiter(metadata)
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let parent = self.parent_of(attributes.parent(), attributes.is_contextual());
        let mut fields = Fields::accepting(&ALLOWED_KEYS);
        attributes.record(&mut fields);
        if fields.get("request_id").is_none() {
            fields.inherit_only(&self.fields_of(parent), "request_id");
        }
        let is_exported = self.destinations.is_some() && has_request_id(&fields);
        let exported = is_exported.then(|| {
            let mut remote = RemoteParent::default();
            attributes.record(&mut remote);
            Exported::Waiting {
                name: attributes.metadata().name(),
                started: self.now(),
                parent: remote.0.or_else(|| self.context_of(parent)),
            }
        });
        let mut record = SpanRecord {
            fields,
            references: 1,
            exported,
        };
        let callsite = attributes.metadata().fields();
        if callsite.field(TRACEPARENT).is_none() {
            self.open(&mut record);
        }
        Id::from_u64(self.spans.insert(record))
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        self.spans.with(span.into_u64(), |record| {
            let mut added = Fields::accepting(&ALLOWED_KEYS);
            values.record(&mut added);
            added.inherit(&record.fields);
            match &mut record.exported {
                Some(Exported::Open { span, .. }) => span.set_attributes(added.attributes()),
                Some(Exported::Waiting { parent, .. }) => {
                    let mut remote = RemoteParent::default();
                    values.record(&mut remote);
                    if remote.0.is_some() {
                        *parent = remote.0;
                    }
                }
                None => {}
            }
            record.fields = added;
        });
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let metadata = event.metadata();
        if metadata.target() == METRIC_TARGET {
            self.record_metric(event);
            return;
        }
        let parent = self.parent_of(event.parent(), event.is_contextual());
        let parent_fields = self.fields_of(parent);
        if metadata.target() == RESTRICTED_TARGET {
            self.record_restricted(event, &parent_fields);
            return;
        }
        let mut fields = Fields::accepting(&ALLOWED_KEYS);
        event.record(&mut fields);
        if fields.get("request_id").is_none() {
            fields.inherit_only(&parent_fields, "request_id");
        }
        let context = self.context_of(parent);
        self.emit_log(*metadata.level(), &fields, context.as_ref());
    }

    fn enter(&self, span: &Id) {
        self.spans.enter(span.into_u64());
    }

    fn exit(&self, span: &Id) {
        self.spans.exit(span.into_u64());
    }

    fn clone_span(&self, span: &Id) -> Id {
        self.spans.retain(span.into_u64());
        span.clone()
    }

    fn try_close(&self, span: Id) -> bool {
        let Some(mut record) = self.spans.release(span.into_u64()) else {
            return false;
        };
        self.open(&mut record);
        if let Some(Exported::Open { mut span, .. }) = record.exported {
            match self.now() {
                Some(now) => span.end_with_timestamp(now),
                None => span.end(),
            }
        }
        true
    }
}
