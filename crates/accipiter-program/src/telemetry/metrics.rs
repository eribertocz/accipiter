//! The metric table of OPS-5.4 and the instruments built from it.
//!
//! A metric observation is a `tracing` event of the target [`METRIC_TARGET`](accipiter_contracts::telemetry::METRIC_TARGET) whose field
//! `metric` names a metric of the table, whose field `value` is the observed value, and whose
//! other fields are its labels. An observation of a metric outside the table, without a value,
//! or with a label the table does not give that metric, is dropped whole: nothing outside the
//! table is ever exported (OPS-5.2, OPS-5.4). An instrument is created at the first observation
//! of its metric, so only the metrics of the functions this build offers are emitted.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_audit::{AuditMonitor, SealingMonitor};
use accipiter_contracts::codes::AlarmCode;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{AlarmChange, CircuitChange, Lane, LimitsMonitor};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{Counter, Gauge, Histogram, Meter};

use super::fields::{FieldValue, Fields};

/// The upper boundaries of every histogram, in seconds (OPS-5.4).
pub const HISTOGRAM_BOUNDARIES: [f64; 15] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0,
];

/// The type of a metric (OPS-5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricType {
    /// A monotonic sum of unsigned increments.
    Counter,
    /// The last value observed.
    Gauge,
    /// A distribution of observed values.
    Histogram,
}

/// One row of the metric table: the name, the type and the labels (OPS-5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricDefinition {
    /// The name of the metric.
    pub name: &'static str,
    /// Its type.
    pub metric_type: MetricType,
    /// Its labels, all of them required.
    pub labels: &'static [&'static str],
}

const fn row(
    name: &'static str,
    metric_type: MetricType,
    labels: &'static [&'static str],
) -> MetricDefinition {
    MetricDefinition {
        name,
        metric_type,
        labels,
    }
}

/// The table of OPS-5.4, with `accipiter_alarms_total` of OPS-5.7.
pub const METRIC_TABLE: [MetricDefinition; 21] = [
    row(
        "accipiter_requests_total",
        MetricType::Counter,
        &["door", "lane", "outcome"],
    ),
    row(
        "accipiter_stage_duration_seconds",
        MetricType::Histogram,
        &["stage"],
    ),
    row("accipiter_cache_hits_total", MetricType::Counter, &["tier"]),
    row(
        "accipiter_cache_misses_total",
        MetricType::Counter,
        &["tier"],
    ),
    row("accipiter_cache_entries", MetricType::Gauge, &["tier"]),
    row("accipiter_cache_bytes", MetricType::Gauge, &["tier"]),
    row(
        "accipiter_cache_evictions_total",
        MetricType::Counter,
        &["tier", "reason"],
    ),
    row(
        "accipiter_cache_discarded_total",
        MetricType::Counter,
        &["tier", "reason"],
    ),
    row(
        "accipiter_cache_shared_failures_total",
        MetricType::Counter,
        &[],
    ),
    row(
        "accipiter_rows_delivered_total",
        MetricType::Counter,
        &["door"],
    ),
    row(
        "accipiter_bytes_delivered_total",
        MetricType::Counter,
        &["door"],
    ),
    row("accipiter_lane_occupancy", MetricType::Gauge, &["lane"]),
    row("accipiter_queue_length", MetricType::Gauge, &["lane"]),
    row(
        "accipiter_queue_wait_seconds",
        MetricType::Histogram,
        &["lane"],
    ),
    row("accipiter_workers_alive", MetricType::Gauge, &["lane"]),
    row(
        "accipiter_workers_replaced_total",
        MetricType::Counter,
        &["lane", "reason"],
    ),
    row(
        "accipiter_circuit_breaker_open",
        MetricType::Gauge,
        &["source"],
    ),
    row("accipiter_sealing_delay_seconds", MetricType::Gauge, &[]),
    row("accipiter_publication_age_seconds", MetricType::Gauge, &[]),
    row(
        "accipiter_issuer_failures_total",
        MetricType::Counter,
        &["issuer", "kind"],
    ),
    row("accipiter_alarms_total", MetricType::Counter, &["type"]),
];

/// The reports of the sealer as metrics: `accipiter_sealing_delay_seconds` and the alarm
/// `audit_seal_delayed` on `accipiter_alarms_total` (OPS-5.4, OPS-5.7, AUD-7.4).
pub struct SealingMetrics;

impl SealingMonitor for SealingMetrics {
    fn sealing_delay(&self, delay: Duration) {
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_sealing_delay_seconds",
            value = delay.as_secs_f64()
        );
    }

    fn seal_delayed(&self) {
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_alarms_total",
            "type" = AlarmCode::AudSealDelayed.alarm_type(),
            value = 1_u64
        );
    }
}

/// Emits the alarm `alarm_type` of an entry of the shared cache that does not verify, on
/// `accipiter_alarms_total`, and the event `ACC_CCH_ENTRY_CORRUPT` of the technical log (CCH-4.3,
/// OPS-5.7).
pub fn cache_entry_corrupt(alarm_type: &'static str) {
    tracing::warn!(code = "ACC_CCH_ENTRY_CORRUPT");
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = alarm_type,
        value = 1_u64
    );
}

/// The type of the alarm of a failed expiry, from the closed list of ADM-6.3 (AUD-9.9): it has no
/// code of its own.
const AUDIT_EXPIRY_FAILED: &str = "audit_expiry_failed";

/// The alarms of reading and expiry of the audit log on `accipiter_alarms_total`:
/// `audit_integrity_broken` (AUD-8.3a) and `audit_expiry_failed` (AUD-9.9) (OPS-5.7). The
/// counter counts openings; a closing emits nothing.
pub struct AuditMetrics;

impl AuditMetrics {
    fn alarm(alarm_type: &'static str) {
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_alarms_total",
            "type" = alarm_type,
            value = 1_u64
        );
    }
}

impl AuditMonitor for AuditMetrics {
    fn integrity_broken(&self) {
        Self::alarm(AlarmCode::AudIntegrityBroken.alarm_type());
    }

    fn expiry_failed(&self) {
        Self::alarm(AUDIT_EXPIRY_FAILED);
    }

    fn expiry_recovered(&self) {}
}

/// The type of the alarm of a circuit breaker that opened, from the closed list of ADM-6.3
/// (LIM-9.6): it has no code of its own.
pub const SOURCE_CIRCUIT_OPEN: &str = "source_circuit_open";

/// The lanes, their queues and the circuit breakers as metrics (OPS-5.4), with the alarm
/// `source_circuit_open` on `accipiter_alarms_total`, counted when it opens (OPS-5.7, LIM-9.6).
pub struct LimitsMetrics;

/// Emits the value of the metric `metric` of `lane`.
macro_rules! lane_metric {
    ($metric:literal, $lane:expr, $value:expr) => {
        tracing::info!(
            target: METRIC_TARGET,
            metric = $metric,
            lane = $lane.as_str(),
            value = $value
        )
    };
}

/// Whether the circuit breaker of `source` is open, as a gauge of 0 or 1.
fn circuit_breaker_open(source: &str, open: bool) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_circuit_breaker_open",
        source,
        value = u64::from(open)
    );
}

impl LimitsMonitor for LimitsMetrics {
    fn occupancy(&self, lane: &Lane, busy: u64, queued: u64) {
        lane_metric!("accipiter_lane_occupancy", lane, busy);
        lane_metric!("accipiter_queue_length", lane, queued);
    }

    fn waited(&self, lane: &Lane, wait: Duration) {
        lane_metric!("accipiter_queue_wait_seconds", lane, wait.as_secs_f64());
    }

    fn circuit(&self, change: &CircuitChange) {
        circuit_breaker_open(&change.source, change.opened);
        if change.alarm == Some(AlarmChange::Opened) {
            AuditMetrics::alarm(SOURCE_CIRCUIT_OPEN);
        }
    }

    fn declared(&self, source: &str) {
        circuit_breaker_open(source, false);
    }
}

/// One instrument of the table.
#[derive(Debug)]
enum Instrument {
    Counter(Counter<u64>),
    Gauge(Gauge<f64>),
    Histogram(Histogram<f64>),
}

/// The instruments of the metrics observed so far.
#[derive(Debug)]
pub struct Instruments {
    meter: Meter,
    created: Mutex<BTreeMap<&'static str, Instrument>>,
}

/// A valid observation: its metric, its labels and its value.
#[derive(Debug, PartialEq)]
pub struct Observation {
    /// The row of the table.
    pub definition: MetricDefinition,
    /// The labels, in the order of the table.
    pub labels: Vec<KeyValue>,
    /// The observed value.
    pub value: FieldValue,
}

/// The observation that `fields` describe, or `None` when it is not one of the table: the
/// metric is unknown, the value is missing or of the wrong kind, or the labels are not exactly
/// those of its row.
pub fn observation(fields: &Fields) -> Option<Observation> {
    let name = fields.text("metric")?;
    let definition = *METRIC_TABLE.iter().find(|row| row.name == name)?;
    let value = fields.get("value")?.clone();
    let value_fits = match definition.metric_type {
        MetricType::Counter => matches!(value, FieldValue::Unsigned(_)),
        MetricType::Gauge | MetricType::Histogram => {
            matches!(value, FieldValue::Float(_) | FieldValue::Unsigned(_))
        }
    };
    let given = fields.attributes();
    let only_table_labels = given
        .iter()
        .all(|label| definition.labels.contains(&label.key.as_str()));
    let labels: Vec<KeyValue> = definition
        .labels
        .iter()
        .filter_map(|label| given.iter().find(|kv| kv.key.as_str() == *label).cloned())
        .collect();
    (value_fits && only_table_labels && labels.len() == definition.labels.len()).then_some(
        Observation {
            definition,
            labels,
            value,
        },
    )
}

/// `value` as a float.
#[allow(
    clippy::cast_precision_loss,
    reason = "a gauge or a histogram of an integer never comes near 2^53"
)]
const fn float_of(value: &FieldValue) -> f64 {
    match value {
        FieldValue::Float(number) => *number,
        FieldValue::Unsigned(number) => *number as f64,
        _ => 0.0,
    }
}

impl Instruments {
    /// No instrument yet, on `meter`.
    pub fn new(meter: Meter) -> Self {
        Self {
            meter,
            created: Mutex::new(BTreeMap::new()),
        }
    }

    /// Records `observation` on the instrument of its metric, created if needed.
    pub fn record(&self, observation: &Observation) {
        let mut created = self.created.lock().unwrap_or_else(PoisonError::into_inner);
        let definition = observation.definition;
        let instrument =
            created
                .entry(definition.name)
                .or_insert_with(|| match definition.metric_type {
                    MetricType::Counter => {
                        Instrument::Counter(self.meter.u64_counter(definition.name).build())
                    }
                    MetricType::Gauge => {
                        Instrument::Gauge(self.meter.f64_gauge(definition.name).build())
                    }
                    MetricType::Histogram => {
                        let histogram = self.meter.f64_histogram(definition.name);
                        let histogram = histogram.with_boundaries(HISTOGRAM_BOUNDARIES.to_vec());
                        Instrument::Histogram(histogram.build())
                    }
                });
        match (instrument, &observation.value) {
            (Instrument::Counter(counter), FieldValue::Unsigned(increment)) => {
                counter.add(*increment, &observation.labels);
            }
            (Instrument::Gauge(gauge), value) => gauge.record(float_of(value), &observation.labels),
            (Instrument::Histogram(histogram), value) => {
                histogram.record(float_of(value), &observation.labels);
            }
            (Instrument::Counter(_), _) => {}
        }
    }
}
