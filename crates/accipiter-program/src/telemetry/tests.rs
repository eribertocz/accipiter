//! Tests of the observability against a local OTLP receiver (OPS-5.1 to OPS-5.5, OPS-5.7).

mod metric_table;
pub mod protobuf;
pub mod receiver;
mod remote_parent;

use std::io::Write;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_contracts::telemetry::{METRIC_TARGET, RESTRICTED_TARGET};
use accipiter_core::{SeededRandomness, TestClock, UtcTimestamp};

use super::endpoint::{LOGS_PATH, METRICS_PATH, TRACES_PATH};
use super::*;
use protobuf::exported_metrics;
use receiver::{Behavior, Receiver};

pub const REQUEST_ID: &str = "01890a5d-ac96-774b-bcce-b302099a8057";

/// A writer that keeps what is written, for the restricted technical log.
#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    /// Everything written so far.
    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The clock of the tests: 2027-01-15T08:00:00Z.
fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        1_800_000_000_000_000_000,
    )))
}

/// The telemetry of a test: to `endpoint`, if any, in development mode, each export bounded by
/// `exchange_time`.
pub fn started(endpoint: Option<&str>, exchange_time: Duration) -> (Telemetry, Captured) {
    let endpoint = endpoint.map(|address| OtlpEndpoint::new(address, true).unwrap());
    let captured = Captured::default();
    let telemetry = Telemetry::start(
        endpoint.as_ref(),
        exchange_time,
        clock(),
        Arc::new(SeededRandomness::new(11)),
        Box::new(captured.clone()),
    )
    .unwrap();
    (telemetry, captured)
}

/// One request's worth of everything: a span with the `request_id`, a log record inside it,
/// and an issuer failure.
pub fn emit_a_request() {
    let span = tracing::info_span!("request", request_id = REQUEST_ID, door = "api");
    let _entered = span.enter();
    tracing::warn!(code = "ACC_INTERNAL", "an event");
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_issuer_failures_total",
        issuer = "company",
        kind = "keys",
        value = 1_u64
    );
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn ops_5_1_the_three_signals_arrive_at_their_paths_in_protobuf() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), emit_a_request);
    telemetry.flush();
    for path in [TRACES_PATH, METRICS_PATH, LOGS_PATH] {
        let requests = receiver.on(path);
        assert_eq!(requests.len(), 1, "{path}");
        let request = &requests[0];
        assert_eq!(request.content_type, "application/x-protobuf", "{path}");
        assert_ne!(request.body.first(), Some(&b'{'), "{path}");
    }
    for path in [TRACES_PATH, LOGS_PATH] {
        assert!(contains(&receiver.on(path)[0].body, REQUEST_ID), "{path}");
    }
    let metrics = exported_metrics(&receiver.on(METRICS_PATH)[0].body);
    assert_eq!(metrics[0].name, "accipiter_issuer_failures_total");
    telemetry.shutdown();
}

#[test]
fn ops_5_1_a_span_or_log_record_without_request_id_is_not_exported() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        let span = tracing::info_span!("orphan", door = "api");
        let _entered = span.enter();
        tracing::warn!(code = "ACC_INTERNAL");
        tracing::warn!(code = "ACC_INTERNAL", request_id = "not-a-request-id");
    });
    telemetry.flush();
    telemetry.shutdown();
    assert!(receiver.received().is_empty());
}

#[test]
fn ops_5_2_the_events_of_libraries_are_never_read() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        let span = tracing::info_span!("request", request_id = REQUEST_ID);
        let _entered = span.enter();
        tracing::warn!(target: "h2::codec", code = "ACC_INTERNAL", kind = "library-event");
    });
    telemetry.flush();
    telemetry.shutdown();
    let logs = receiver.received();
    assert!(logs.iter().all(|request| request.path != LOGS_PATH));
}

#[test]
fn ops_5_1_without_the_endpoint_nothing_is_exported() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(None, EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), emit_a_request);
    telemetry.flush();
    telemetry.shutdown();
    std::thread::sleep(Duration::from_millis(200));
    assert!(receiver.received().is_empty());
}

/// Values, SQL, tokens, a ticket, a user and a table name that observability never carries.
const SECRETS: [&str; 6] = [
    "SELECT amount FROM sales_2026",
    "eyJhbGciOiJFZERTQSJ9.secret",
    "ticket-4f1d",
    "Alice Example",
    "filter-value-42",
    "raw_sales_table",
];

/// Emits every secret in a field that is not allowed, in the message, as a `Debug` value of an
/// allowed key, and as a label outside the table.
fn emit_secrets() {
    let span = tracing::info_span!(
        "request",
        request_id = REQUEST_ID,
        sql = SECRETS[0],
        token = SECRETS[1],
    );
    let _entered = span.enter();
    tracing::warn!(
        code = "ACC_INTERNAL",
        ticket = SECRETS[2],
        subject = SECRETS[3],
        "{}",
        SECRETS[4]
    );
    tracing::warn!(code = "ACC_INTERNAL", door = ?SECRETS[5]);
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_issuer_failures_total",
        issuer = "company",
        kind = "keys",
        subject = SECRETS[3],
        value = 1_u64
    );
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_issuer_failures_total",
        issuer = "company",
        kind = "keys",
        value = 1_u64
    );
}

#[test]
fn ops_5_2_values_sql_and_tokens_never_leave() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, captured) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), emit_secrets);
    telemetry.flush();
    let exports = [TRACES_PATH, METRICS_PATH, LOGS_PATH].map(|path| receiver.on(path));
    assert!(exports.iter().all(|requests| !requests.is_empty()));
    for request in exports.iter().flatten() {
        for secret in SECRETS {
            assert!(
                !contains(&request.body, secret),
                "{secret} on {}",
                request.path
            );
        }
    }
    assert_eq!(captured.text(), "");
    telemetry.shutdown();
}

#[test]
fn ops_5_3_adm_10_4_the_restricted_log_has_exactly_its_members() {
    let (telemetry, captured) = started(None, EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        let span = tracing::info_span!("request", request_id = REQUEST_ID);
        let _entered = span.enter();
        tracing::error!(
            target: RESTRICTED_TARGET,
            code = "ACC_INTERNAL",
            detail = "the worker \"duckdb\" ended"
        );
        tracing::error!(target: RESTRICTED_TARGET, code = "NOT_A_CODE", detail = "x");
    });
    assert_eq!(
        captured.text(),
        format!(
            "{{\"time\":\"2027-01-15T08:00:00.000000000Z\",\"request_id\":\"{REQUEST_ID}\",\
             \"code\":\"ACC_INTERNAL\",\"detail\":\"the worker \\\"duckdb\\\" ended\",\
             \"timestamp\":\"2027-01-15T08:00:00.000000000Z\",\"level\":\"error\",\
             \"message\":\"ACC_INTERNAL\"}}\n"
        )
    );
    let line: serde_json::Value = serde_json::from_str(captured.text().trim_end()).unwrap();
    let mut members: Vec<&String> = line.as_object().unwrap().keys().collect();
    members.sort();
    assert_eq!(
        members,
        [
            "code",
            "detail",
            "level",
            "message",
            "request_id",
            "time",
            "timestamp"
        ]
    );
}

#[test]
fn ops_5_3_the_restricted_log_is_never_exported() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, captured) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        tracing::error!(
            target: RESTRICTED_TARGET,
            request_id = REQUEST_ID,
            code = "ACC_INTERNAL",
            detail = "internal-detail-7"
        );
    });
    telemetry.flush();
    telemetry.shutdown();
    assert!(captured.text().contains("internal-detail-7"));
    assert!(
        receiver
            .received()
            .iter()
            .all(|request| !contains(&request.body, "internal-detail-7"))
    );
}

#[test]
fn err_1_6_an_entry_of_the_restricted_target_never_reaches_any_export() {
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, captured) = started(Some(&receiver.endpoint), EXCHANGE_TIME);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        let span = tracing::info_span!("request", request_id = REQUEST_ID);
        let _entered = span.enter();
        tracing::warn!(code = "ACC_INTERNAL");
        tracing::error!(
            target: RESTRICTED_TARGET,
            code = "ACC_INTERNAL",
            detail = "engine-message-of-table-orders"
        );
    });
    telemetry.flush();
    telemetry.shutdown();
    assert!(captured.text().contains("engine-message-of-table-orders"));
    assert!(!receiver.on(LOGS_PATH).is_empty());
    for request in receiver.received() {
        assert!(!contains(&request.body, "engine-message-of-table-orders"));
        assert!(!contains(&request.body, RESTRICTED_TARGET));
    }
}

/// Whether 1000 requests' worth of emission with `telemetry` ends within five seconds.
fn emission_ends_in_time(telemetry: &Arc<Telemetry>) -> bool {
    let (sender, receiver) = mpsc::channel();
    let telemetry = Arc::clone(telemetry);
    std::thread::spawn(move || {
        tracing::dispatcher::with_default(telemetry.dispatch(), || {
            for _ in 0..1000 {
                emit_a_request();
            }
        });
        let _ = sender.send(());
    });
    receiver.recv_timeout(Duration::from_secs(5)).is_ok()
}

#[test]
fn ops_5_5_a_hanging_or_absent_destination_never_blocks_the_emitter() {
    let hanging = Receiver::start(Behavior::Hanging);
    let (telemetry, _) = started(Some(&hanging.endpoint), Duration::from_secs(30));
    tracing::dispatcher::with_default(telemetry.dispatch(), emit_a_request);
    let blocked = Arc::new(telemetry);
    let flushing = Arc::clone(&blocked);
    std::thread::spawn(move || flushing.flush());
    assert!(!hanging.on(TRACES_PATH).is_empty());
    assert!(emission_ends_in_time(&blocked));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let (unreachable, _) = started(Some(&address), Duration::from_secs(1));
    let unreachable = Arc::new(unreachable);
    assert!(emission_ends_in_time(&unreachable));
    unreachable.flush();
    unreachable.shutdown();
}
