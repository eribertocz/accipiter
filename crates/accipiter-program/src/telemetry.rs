//! Observability: OTLP over HTTP with protobuf bodies, the restricted technical log and the
//! metric table (OPS-5).
//!
//! The other crates never name OpenTelemetry (TEC-3.4): they emit spans, events and metric
//! observations through the `tracing` facade. The program installs [`Telemetry`], a `tracing`
//! subscriber of its own that turns them into OTLP traces, logs and metrics and exports them to
//! `telemetry.otlp_endpoint` through its own `hyper` HTTPS client (ENG-1.6). Without the
//! endpoint nothing is exported. The restricted technical log is written to standard error
//! whatever the endpoint.
//!
//! # Emitting
//!
//! - A span or an event is exported with the fields whose key is one of
//!   [`fields::ALLOWED_KEYS`], read only when `tracing` hands them over as a string, an integer, a
//!   float or a boolean; every other field, the message included, is dropped (OPS-5.2). It is
//!   exported only with a valid `request_id`, its own or that of an enclosing span (OPS-5.1).
//! - A span whose field `traceparent` has the W3C form has the context it names as its remote
//!   parent (REC-3.3). The door may declare the field and give its value later, before the first
//!   child or log record of the span. It is never exported.
//! - A metric observation is an event of the target
//!   [`METRIC_TARGET`](accipiter_contracts::telemetry::METRIC_TARGET) with the fields
//!   `metric` (a name of [`metrics::METRIC_TABLE`]), `value` (an unsigned increment for a
//!   counter, a float or an unsigned value for a gauge or a histogram) and exactly the labels of
//!   its row. Any other observation is dropped whole (OPS-5.4).
//! - An entry of the restricted technical log is an event of the target
//!   [`RESTRICTED_TARGET`](accipiter_contracts::telemetry::RESTRICTED_TARGET) with the fields `request_id`, `code` (a code of the registry) and
//!   `detail` (OPS-5.3).

pub mod client;
pub mod endpoint;
pub mod export;
pub mod fields;
pub mod forward;
pub mod identifiers;
pub mod metrics;
pub mod restricted;
pub mod spans;
pub mod subscriber;
pub mod time;
pub mod trace_context;

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{Clock, Randomness};
use opentelemetry::logs::LoggerProvider as _;
use opentelemetry::metrics::MeterProvider as _;
use opentelemetry::trace::TracerProvider as _;

pub use client::EXCHANGE_TIME;
pub use endpoint::{EndpointProblem, OtlpEndpoint};
pub use export::ExportFailure;

use export::{Providers, providers};
use metrics::Instruments;
use restricted::RestrictedLog;
use subscriber::{Destinations, TelemetrySubscriber};

/// The name of the instrumentation scope of every exported item.
const SCOPE: &str = "accipiter";

/// The installed observability: the subscriber and, with an endpoint, its exporters.
#[derive(Debug)]
pub struct Telemetry {
    dispatch: tracing::Dispatch,
    providers: Option<Providers>,
}

impl Telemetry {
    /// Builds the subscriber. With `endpoint`, the general stream is exported there, each
    /// export bounded by `exchange_time`, with trace and span identifiers drawn from
    /// `randomness`; without it, nothing is exported. The restricted technical log is written to
    /// `restricted`, with the time of `clock`,
    /// which is that of the spans too.
    ///
    /// # Errors
    ///
    /// [`ExportFailure`] when the exporters cannot be built.
    pub fn start(
        endpoint: Option<&OtlpEndpoint>,
        exchange_time: Duration,
        clock: Arc<dyn Clock>,
        randomness: Arc<dyn Randomness>,
        restricted: Box<dyn Write + Send>,
    ) -> Result<Self, ExportFailure> {
        let providers = endpoint
            .map(|endpoint| providers(endpoint, exchange_time, randomness))
            .transpose()?;
        let destinations = providers.as_ref().map(|providers| Destinations {
            tracer: providers.tracer.tracer(SCOPE),
            logger: providers.logger.logger(SCOPE),
            instruments: Instruments::new(providers.meter.meter(SCOPE)),
        });
        let restricted = RestrictedLog::new(Arc::clone(&clock), restricted);
        let subscriber = TelemetrySubscriber::new(destinations, restricted, clock);
        Ok(Self {
            dispatch: tracing::Dispatch::new(subscriber),
            providers,
        })
    }

    /// The dispatcher to install around the work of the program.
    pub fn dispatch(&self) -> &tracing::Dispatch {
        &self.dispatch
    }

    /// Exports what is queued now. A destination that does not answer delays only this call,
    /// by the time limit of one export at most per signal (OPS-5.5).
    #[cfg(test)]
    pub fn flush(&self) {
        if let Some(providers) = &self.providers {
            providers.flush();
        }
    }

    /// [`Self::shutdown`], waiting for it at most `limit`: a destination that does not answer
    /// does not delay the stop of the program further (ADM-10.3).
    pub fn shutdown_within(self, limit: Duration) {
        let (sender, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            self.shutdown();
            let _ = sender.send(());
        });
        let _ = ended.recv_timeout(limit);
    }

    /// Exports what is queued and stops the exporters.
    pub fn shutdown(&self) {
        if let Some(providers) = &self.providers {
            providers.shutdown();
        }
    }
}

#[cfg(test)]
pub mod tests;
