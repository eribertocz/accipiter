//! The three OTLP exporters over HTTP with protobuf bodies, and the providers that batch for
//! them (OPS-5.1, OPS-5.5).
//!
//! Spans and log records are queued by batch processors and metrics are read by a periodic
//! reader; each runs on a thread of its own and exports through [`TelemetryClient`]. A full
//! queue drops the item: an exporter never makes a request wait (OPS-5.5).

use std::sync::Arc;
use std::time::Duration;

use accipiter_core::Randomness;
use opentelemetry_otlp::{
    LogExporter, MetricExporter, Protocol, SpanExporter, WithExportConfig, WithHttpConfig,
};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};

use super::client::{ExchangeFailure, TelemetryClient};
use super::endpoint::{LOGS_PATH, METRICS_PATH, OtlpEndpoint, TRACES_PATH};
use super::identifiers::PortIdGenerator;

/// The name of the service on every exported item.
const SERVICE_NAME: &str = "accipiter";

/// How often the metrics are exported.
const METRIC_INTERVAL: Duration = Duration::from_secs(60);

/// Why the exporters cannot be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFailure {
    /// The certificate authorities of the platform cannot be read.
    CertificateAuthorities,
    /// An exporter refused its settings.
    Exporter,
}

/// The three providers, each with its exporter.
#[derive(Debug)]
pub struct Providers {
    /// Traces.
    pub tracer: SdkTracerProvider,
    /// Metrics.
    pub meter: SdkMeterProvider,
    /// Logs.
    pub logger: SdkLoggerProvider,
}

/// The resource of every item: the service name only. No attribute is read from the
/// environment, so none can escape the allowed keys (OPS-5.2).
fn resource() -> Resource {
    Resource::builder_empty()
        .with_service_name(SERVICE_NAME)
        .build()
}

/// Builds the three providers, which export to `endpoint` through a client bounded by
/// `exchange_time`, with identifiers drawn from `randomness`.
///
/// # Errors
///
/// [`ExportFailure`] when the client or an exporter cannot be built.
pub fn providers(
    endpoint: &OtlpEndpoint,
    exchange_time: Duration,
    randomness: Arc<dyn Randomness>,
) -> Result<Providers, ExportFailure> {
    let client =
        TelemetryClient::new(endpoint.scheme(), exchange_time).map_err(
            |failure| match failure {
                ExchangeFailure::CertificateAuthorities => ExportFailure::CertificateAuthorities,
                _ => ExportFailure::Exporter,
            },
        )?;
    let spans = SpanExporter::builder()
        .with_http()
        .with_http_client(client.clone())
        .with_protocol(Protocol::HttpBinary)
        .with_endpoint(endpoint.signal(TRACES_PATH))
        .with_timeout(exchange_time)
        .build()
        .map_err(|_| ExportFailure::Exporter)?;
    let metrics = MetricExporter::builder()
        .with_http()
        .with_http_client(client.clone())
        .with_protocol(Protocol::HttpBinary)
        .with_endpoint(endpoint.signal(METRICS_PATH))
        .with_timeout(exchange_time)
        .build()
        .map_err(|_| ExportFailure::Exporter)?;
    let logs = LogExporter::builder()
        .with_http()
        .with_http_client(client)
        .with_protocol(Protocol::HttpBinary)
        .with_endpoint(endpoint.signal(LOGS_PATH))
        .with_timeout(exchange_time)
        .build()
        .map_err(|_| ExportFailure::Exporter)?;
    let reader = PeriodicReader::builder(metrics)
        .with_interval(METRIC_INTERVAL)
        .build();
    Ok(Providers {
        tracer: SdkTracerProvider::builder()
            .with_sampler(Sampler::AlwaysOn)
            .with_id_generator(PortIdGenerator::new(randomness))
            .with_resource(resource())
            .with_batch_exporter(spans)
            .build(),
        meter: SdkMeterProvider::builder()
            .with_resource(resource())
            .with_reader(reader)
            .build(),
        logger: SdkLoggerProvider::builder()
            .with_resource(resource())
            .with_batch_exporter(logs)
            .build(),
    })
}

impl Providers {
    /// Exports what is queued now; a failure is not reported (OPS-5.5).
    #[cfg(test)]
    pub fn flush(&self) {
        let _ = self.tracer.force_flush();
        let _ = self.meter.force_flush();
        let _ = self.logger.force_flush();
    }

    /// Exports what is queued and stops the exporters.
    pub fn shutdown(&self) {
        let _ = self.tracer.shutdown();
        let _ = self.meter.shutdown();
        let _ = self.logger.shutdown();
    }
}
