//! The OTLP destination of the audit log: the security system of the company (AUD-8.7, OPS-5.6).
//!
//! Each confirmed record becomes one OTLP log record, sent over HTTP with a protobuf body to
//! `<audit.forward.otlp_endpoint>/v1/logs` by an exporter of its own, never the exporters of the
//! general stream (OPS-5.1): the two streams are never mixed. A log record holds `event_name`
//! `accipiter.audit.record`, `severity_number` `INFO`, `time_unix_nano` the instant of the
//! record, its observation instant by the injected clock, the Search JSON of the record as its
//! `body` and the attributes `accipiter.audit.chain_id`, `accipiter.audit.seq`,
//! `accipiter.audit.category` and `accipiter.audit.hash`. The resource holds `service.name`,
//! `service.version` and `service.instance.id`. The value of `authorization`, if any, is sent as
//! the `Authorization` header and kept only by the exporter: it is never printed (AUD-8.7).
//!
//! The exporter calls the blocking [`TelemetryClient`]; each batch is therefore sent on a thread
//! of the blocking pool, so that no thread of the requests waits for the receiver (AUD-8.6).

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use accipiter_audit::{AuditDestination, BatchRefused, ConfirmedRecord};
use accipiter_core::Clock;
use accipiter_ports::{PortFuture, UtcTimestamp};
use opentelemetry::logs::{AnyValue, LogRecord as _, Logger as _, LoggerProvider as _, Severity};
use opentelemetry::{InstrumentationScope, KeyValue};
use opentelemetry_otlp::{LogExporter, Protocol, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::{
    LogBatch, LogExporter as _, SdkLogRecord, SdkLogger, SdkLoggerProvider,
};

use super::client::{ExchangeFailure, TelemetryClient};
use super::endpoint::{LOGS_PATH, OtlpEndpoint};
use super::export::ExportFailure;

/// The `event_name` of every forwarded record (AUD-8.7).
pub const EVENT_NAME: &str = "accipiter.audit.record";

/// The name of the service, and of the instrumentation scope.
const SERVICE_NAME: &str = "accipiter";

/// The nanoseconds of one second.
const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// The version of the service.
const SERVICE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What a forwarded record is sent with, apart from its own fields.
pub struct ForwardTarget<'a> {
    /// `audit.forward.otlp_endpoint`.
    pub endpoint: &'a OtlpEndpoint,
    /// The value of the secret `audit.forward.authorization`, if any.
    pub authorization: Option<&'a str>,
    /// `service.instance.id`: the replica.
    pub instance: &'a str,
    /// The longest time one batch may take.
    pub exchange_time: Duration,
}

/// The security system, reached through OTLP over HTTP.
pub struct OtlpAuditDestination {
    exporter: Arc<LogExporter>,
    logger: SdkLogger,
    scope: InstrumentationScope,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for OtlpAuditDestination {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OtlpAuditDestination")
            .finish_non_exhaustive()
    }
}

impl OtlpAuditDestination {
    /// The destination of `target`, which reads the observation instant from `clock`.
    ///
    /// # Errors
    ///
    /// [`ExportFailure`] when the client or the exporter cannot be built.
    pub fn new(target: &ForwardTarget<'_>, clock: Arc<dyn Clock>) -> Result<Self, ExportFailure> {
        let client = TelemetryClient::new(target.endpoint.scheme(), target.exchange_time).map_err(
            |failure| match failure {
                ExchangeFailure::CertificateAuthorities => ExportFailure::CertificateAuthorities,
                _ => ExportFailure::Exporter,
            },
        )?;
        let headers: HashMap<String, String> = target
            .authorization
            .map(|value| ("authorization".to_owned(), value.to_owned()))
            .into_iter()
            .collect();
        let mut exporter = LogExporter::builder()
            .with_http()
            .with_http_client(client)
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(target.endpoint.signal(LOGS_PATH))
            .with_timeout(target.exchange_time)
            .with_headers(headers)
            .build()
            .map_err(|_| ExportFailure::Exporter)?;
        exporter.set_resource(&resource(target.instance));
        let logger = SdkLoggerProvider::builder().build().logger(SERVICE_NAME);
        Ok(Self {
            exporter: Arc::new(exporter),
            logger,
            scope: InstrumentationScope::builder(SERVICE_NAME).build(),
            clock,
        })
    }

    /// The log record of `record`, observed at `observed`; `None` when its instant cannot be
    /// sent.
    fn log_record(&self, record: &ConfirmedRecord, observed: SystemTime) -> Option<SdkLogRecord> {
        let mut log = self.logger.create_log_record();
        log.set_event_name(EVENT_NAME);
        log.set_severity_number(Severity::Info);
        log.set_timestamp(system_time(record.time)?);
        log.set_observed_timestamp(observed);
        log.set_body(AnyValue::from(record.search_json.clone()));
        log.add_attribute("accipiter.audit.chain_id", record.chain_id.clone());
        log.add_attribute(
            "accipiter.audit.seq",
            i64::try_from(record.seq.get()).unwrap_or(i64::MAX),
        );
        log.add_attribute("accipiter.audit.category", record.category.clone());
        log.add_attribute("accipiter.audit.hash", record.hash.clone());
        Some(log)
    }
}

/// The resource of every forwarded record (AUD-8.7). No attribute is read from the environment.
fn resource(instance: &str) -> Resource {
    Resource::builder_empty()
        .with_service_name(SERVICE_NAME)
        .with_attributes([
            KeyValue::new("service.version", SERVICE_VERSION),
            KeyValue::new("service.instance.id", instance.to_owned()),
        ])
        .build()
}

/// `instant` as the time of the OpenTelemetry crates. The value is built from its seconds and
/// nanoseconds since the Unix epoch by the `serde` form of [`SystemTime`], so that no clock is
/// read or named here (ENG-4.2). `None` for an instant before 1970, which no record of Accipiter
/// holds.
fn system_time(instant: UtcTimestamp) -> Option<SystemTime> {
    let nanoseconds = instant.unix_nanoseconds();
    let seconds = u64::try_from(nanoseconds.div_euclid(NANOSECONDS_PER_SECOND)).ok()?;
    let fraction = u32::try_from(nanoseconds.rem_euclid(NANOSECONDS_PER_SECOND)).ok()?;
    serde_json::from_value(serde_json::json!({
        "secs_since_epoch": seconds,
        "nanos_since_epoch": fraction,
    }))
    .ok()
}

/// Sends `records` through `exporter` on the calling thread, which must not be a thread of the
/// runtime: the exporter waits for the blocking client.
fn export_blocking(
    exporter: &LogExporter,
    records: &[SdkLogRecord],
    scope: &InstrumentationScope,
) -> Result<(), BatchRefused> {
    let pairs: Vec<(&SdkLogRecord, &InstrumentationScope)> =
        records.iter().map(|record| (record, scope)).collect();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| BatchRefused)?;
    runtime
        .block_on(exporter.export(LogBatch::new(&pairs)))
        .map_err(|_| BatchRefused)
}

impl AuditDestination for OtlpAuditDestination {
    fn send<'a>(
        &'a self,
        batch: &'a [ConfirmedRecord],
    ) -> PortFuture<'a, Result<(), BatchRefused>> {
        Box::pin(async move {
            let observed = system_time(self.clock.now_utc()).ok_or(BatchRefused)?;
            let records: Vec<SdkLogRecord> = batch
                .iter()
                .map(|record| self.log_record(record, observed))
                .collect::<Option<_>>()
                .ok_or(BatchRefused)?;
            let exporter = Arc::clone(&self.exporter);
            let scope = self.scope.clone();
            tokio::task::spawn_blocking(move || export_blocking(&exporter, &records, &scope))
                .await
                .map_err(|_| BatchRefused)?
        })
    }
}

#[cfg(test)]
mod tests;
