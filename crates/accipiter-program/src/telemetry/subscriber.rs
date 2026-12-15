//! The `tracing` subscriber of the program: it turns the spans and events the other crates
//! emit into OTLP traces, logs and metrics, and the entries of the restricted technical log into
//! lines on standard error (OPS-5.1, OPS-5.3, OPS-5.4).
//!
//! An event of the target [`METRIC_TARGET`] is a metric observation, one of the target
//! [`RESTRICTED_TARGET`] an entry of the restricted log, and any other event a log record. A
//! span or a log record is exported only with a valid `request_id`, its own or that of an
//! enclosing span (OPS-5.1), and only with the fields of the allowed keys (OPS-5.2).
//!
//! The times of the exported items are those `opentelemetry_sdk` stamps, as it does for every
//! metric: this file names no clock. The time of the restricted technical log comes from the
//! injected clock (ENG-4.2).

use accipiter_contracts::telemetry::{METRIC_TARGET, RESTRICTED_TARGET};
use accipiter_core::RequestId;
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
use super::spans::{SpanRecord, SpanTable};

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
#[derive(Debug)]
pub struct TelemetrySubscriber {
    destinations: Option<Destinations>,
    restricted: RestrictedLog,
    spans: SpanTable,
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
    /// exports the general stream.
    pub fn new(destinations: Option<Destinations>, restricted: RestrictedLog) -> Self {
        Self {
            destinations,
            restricted,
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

    /// The fields and the exported context of the span `parent`, if it is alive.
    fn parent_state(&self, parent: Option<u64>) -> (Fields, Option<SpanContext>) {
        parent
            .and_then(|parent| {
                self.spans.with(parent, |record| {
                    (record.fields.clone(), record.context.clone())
                })
            })
            .unwrap_or_else(|| (Fields::accepting(&ALLOWED_KEYS), None))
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
        let (parent_fields, parent_span) = self.parent_state(parent);
        let mut fields = Fields::accepting(&ALLOWED_KEYS);
        attributes.record(&mut fields);
        if fields.get("request_id").is_none() {
            fields.inherit_only(&parent_fields, "request_id");
        }
        let exported = self
            .destinations
            .as_ref()
            .filter(|_| has_request_id(&fields))
            .map(|destinations| {
                let builder = destinations
                    .tracer
                    .span_builder(attributes.metadata().name())
                    .with_attributes(fields.attributes());
                destinations
                    .tracer
                    .build_with_context(builder, &parent_context(parent_span))
            });
        let context = exported.as_ref().map(|span| span.span_context().clone());
        let identifier = self.spans.insert(SpanRecord {
            fields,
            references: 1,
            exported,
            context,
        });
        Id::from_u64(identifier)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        self.spans.with(span.into_u64(), |record| {
            let mut added = Fields::accepting(&ALLOWED_KEYS);
            values.record(&mut added);
            added.inherit(&record.fields);
            if let Some(exported) = record.exported.as_mut() {
                exported.set_attributes(added.attributes());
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
        let (parent_fields, context) = self.parent_state(parent);
        if metadata.target() == RESTRICTED_TARGET {
            self.record_restricted(event, &parent_fields);
            return;
        }
        let mut fields = Fields::accepting(&ALLOWED_KEYS);
        event.record(&mut fields);
        if fields.get("request_id").is_none() {
            fields.inherit_only(&parent_fields, "request_id");
        }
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
        let Some(record) = self.spans.release(span.into_u64()) else {
            return false;
        };
        if let Some(mut exported) = record.exported {
            exported.end();
        }
        true
    }
}
