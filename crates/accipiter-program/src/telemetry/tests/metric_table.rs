//! The metric table of OPS-5.4 and OPS-5.7, against a local OTLP receiver.

use accipiter_contracts::telemetry::METRIC_TARGET;

use super::super::endpoint::METRICS_PATH;
use super::super::metrics::{METRIC_TABLE, MetricType};
use super::protobuf::{ExportedMetric, exported_boundaries, exported_metrics};
use super::receiver::{Behavior, Receiver};
use super::{EXCHANGE_TIME, emit_a_request, started};

/// The type name the test decoder gives each type of the table.
const fn type_name(metric_type: MetricType) -> &'static str {
    match metric_type {
        MetricType::Counter => "counter",
        MetricType::Gauge => "gauge",
        MetricType::Histogram => "histogram",
    }
}

/// One observation of a metric, with a value for each label.
macro_rules! observe {
    ($name:literal, $value:expr $(, $label:tt = $label_value:literal)*) => {
        tracing::info!(target: METRIC_TARGET, metric = $name, $($label = $label_value,)* value = $value)
    };
}

/// One observation of each metric of the table, with a value for each label.
fn observe_every_metric() {
    observe!(
        "accipiter_requests_total",
        1_u64,
        door = "api",
        lane = "screen",
        outcome = "ok"
    );
    observe!("accipiter_stage_duration_seconds", 0.25_f64, stage = "3");
    observe!("accipiter_cache_hits_total", 1_u64, tier = "memory");
    observe_the_other_cache_metrics();
    observe!("accipiter_rows_delivered_total", 10_u64, door = "api");
    observe!("accipiter_bytes_delivered_total", 512_u64, door = "api");
    observe!("accipiter_lane_occupancy", 2_u64, lane = "screen");
    observe!("accipiter_queue_length", 0_u64, lane = "screen");
    observe!("accipiter_queue_wait_seconds", 0.5_f64, lane = "screen");
    observe!("accipiter_workers_alive", 4_u64, lane = "screen");
    observe!(
        "accipiter_workers_replaced_total",
        1_u64,
        lane = "screen",
        reason = "memory"
    );
    observe!("accipiter_circuit_breaker_open", 0_u64, source = "sales");
    observe!("accipiter_sealing_delay_seconds", 1.5_f64);
    observe!("accipiter_publication_age_seconds", 30.0_f64);
    observe!(
        "accipiter_issuer_failures_total",
        1_u64,
        issuer = "company",
        kind = "keys"
    );
    observe!("accipiter_alarms_total", 1_u64, "type" = "chain_broken");
    observe!("accipiter_unknown_total", 1_u64, door = "api");
    observe!("accipiter_requests_total", 1_u64, door = "api");
    observe!(
        "accipiter_cache_hits_total",
        1_u64,
        tier = "memory",
        door = "api"
    );
    observe!(
        "accipiter_requests_total",
        1.0_f64,
        door = "api",
        lane = "screen",
        outcome = "ok"
    );
}

/// One observation of each metric of the cache but the hits.
fn observe_the_other_cache_metrics() {
    observe!("accipiter_cache_misses_total", 1_u64, tier = "memory");
    observe!("accipiter_cache_entries", 3_u64, tier = "memory");
    observe!("accipiter_cache_bytes", 4096_u64, tier = "memory");
    observe!(
        "accipiter_cache_evictions_total",
        1_u64,
        tier = "memory",
        reason = "space"
    );
    observe!(
        "accipiter_cache_discarded_total",
        1_u64,
        tier = "memory",
        reason = "too_large"
    );
    observe!("accipiter_cache_shared_failures_total", 1_u64);
}

#[test]
fn ops_5_4_the_emitted_metrics_are_those_of_the_table() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), observe_every_metric);
    telemetry.flush();
    let mut exported = exported_metrics(&receiver.on(METRICS_PATH)[0].body);
    exported.sort();
    let mut expected: Vec<ExportedMetric> = METRIC_TABLE
        .iter()
        .map(|row| ExportedMetric {
            name: row.name.to_owned(),
            metric_type: type_name(row.metric_type),
            labels: vec![row.labels.iter().map(|label| (*label).to_owned()).collect()],
        })
        .collect();
    expected.sort();
    for metric in &mut exported {
        for labels in &mut metric.labels {
            let row = METRIC_TABLE
                .iter()
                .find(|row| row.name == metric.name)
                .unwrap();
            labels.sort_by_key(|label| row.labels.iter().position(|known| known == label));
        }
    }
    assert_eq!(exported, expected);
    telemetry.shutdown();
}

#[test]
fn ops_5_4_every_histogram_has_the_boundaries_in_seconds() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), observe_every_metric);
    telemetry.flush();
    let boundaries = exported_boundaries(&receiver.on(METRICS_PATH)[0].body);
    let expected = vec![
        0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0,
    ];
    assert_eq!(boundaries, [expected.clone(), expected]);
    telemetry.shutdown();
}

#[test]
fn ops_5_4_only_the_metrics_observed_are_emitted() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), emit_a_request);
    telemetry.flush();
    let exported = exported_metrics(&receiver.on(METRICS_PATH)[0].body);
    let names: Vec<&str> = exported.iter().map(|metric| metric.name.as_str()).collect();
    assert_eq!(names, ["accipiter_issuer_failures_total"]);
    telemetry.shutdown();
}

#[test]
fn ops_5_7_the_alarm_metric_has_the_label_type() {
    let row = METRIC_TABLE
        .iter()
        .find(|row| row.name == "accipiter_alarms_total")
        .unwrap();
    assert_eq!(row.metric_type, MetricType::Counter);
    assert_eq!(row.labels, ["type"]);
}

// Covers: behavior/cache.md#13
#[test]
fn cch_4_3_an_entry_that_does_not_verify_raises_its_alarm() {
    use super::super::metrics::cache_entry_corrupt;

    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        cache_entry_corrupt("cache_entry_corrupt");
    });
    telemetry.flush();
    let body = &receiver.on(METRICS_PATH)[0].body;
    let exported = exported_metrics(body);
    let names: Vec<&str> = exported.iter().map(|metric| metric.name.as_str()).collect();
    assert_eq!(names, ["accipiter_alarms_total"]);
    let label = b"cache_entry_corrupt";
    assert!(body.windows(label.len()).any(|window| window == label));
    telemetry.shutdown();
}

#[test]
fn aud_7_4_the_reports_of_the_sealer_are_the_delay_and_the_alarm_of_the_table() {
    use std::time::Duration;

    use accipiter_audit::SealingMonitor;

    use super::super::metrics::SealingMetrics;

    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        SealingMetrics.seal_delayed();
        SealingMetrics.sealing_delay(Duration::from_secs(600));
    });
    telemetry.flush();
    let body = &receiver.on(METRICS_PATH)[0].body;
    let exported = exported_metrics(body);
    let names: Vec<(&str, &str)> = exported
        .iter()
        .map(|metric| (metric.name.as_str(), metric.metric_type))
        .collect();
    assert_eq!(
        names,
        [
            ("accipiter_alarms_total", "counter"),
            ("accipiter_sealing_delay_seconds", "gauge"),
        ]
    );
    assert!(
        body.windows("audit_seal_delayed".len())
            .any(|window| window == b"audit_seal_delayed")
    );
    telemetry.shutdown();
}
