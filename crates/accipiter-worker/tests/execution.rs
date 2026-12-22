//! EXD-5 and EXD-6 through real worker processes, and in the main process where the mode
//! changes how a limit is applied.

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use accipiter_executor_duckdb::{ExecutionError, FailureCode, RecordBatch};
use arrow::array::{
    Array, Decimal128Array, Decimal256Array, FixedSizeBinaryArray, Float64Array, Int32Array,
    StringArray, TimestampMicrosecondArray,
};
use arrow::datatypes::{DataType, TimeUnit};
use common::{
    Context, HandClock, bigint, in_process, integer, limits, plan, pool, rows, run, run_in,
    run_in_process, simple, text,
};
use serde_json::json;

/// A query that runs for minutes unless it is interrupted.
const LONG_QUERY: &str = "SELECT count(*) AS n FROM range(100000000000) AS a WHERE a.range % 7 = 3";

fn column<T: 'static>(batches: &[RecordBatch], index: usize) -> &T {
    batches[0]
        .column(index)
        .as_any()
        .downcast_ref::<T>()
        .unwrap()
}

#[test]
fn exd_5_1_the_sql_is_prepared_as_it_is_with_parameters_bound_by_position() {
    let (pool, _) = pool("positions", 1, 100);
    let sql = "SELECT CAST($2 AS VARCHAR) AS second, CAST($1 AS INTEGER) AS first";
    let parameters = json!([
        {"position": 2, "logical_type": {"kind": "text"}, "value": "two"},
        {"position": 1, "logical_type": integer(), "value": 1},
    ]);
    let plan = plan(
        sql,
        &[("second", text(), true), ("first", integer(), true)],
        &[],
        parameters,
    );
    let batches = run(&pool, &plan).unwrap();
    assert_eq!(column::<StringArray>(&batches, 0).value(0), "two");
    assert_eq!(column::<Int32Array>(&batches, 1).value(0), 1);
}

#[test]
fn exd_5_2_parameters_keep_their_exact_values() {
    let (pool, _) = pool("exact", 1, 100);
    let sql = "SELECT CAST($1 AS DECIMAL(38, 2)) AS amount, CAST($2 AS TIMESTAMPTZ) AS at, \
               list_contains($3, 'b') AS found";
    let decimal = json!({"kind": "decimal", "precision": 38, "scale": 2});
    let instant = json!({"kind": "timestamp", "precision": "us", "with_time_zone": true});
    let parameters = json!([
        {"position": 1, "logical_type": decimal, "value": "123456789012345678901234567890123456.78"},
        {"position": 2, "logical_type": instant, "value": "2026-03-01T10:00:00.25Z"},
        {"position": 3, "logical_type": {"kind": "list", "element": {"kind": "text"}}, "value": ["a", "b", null]},
    ]);
    let columns = [
        ("amount", decimal, true),
        ("at", instant, true),
        ("found", json!({"kind": "boolean"}), true),
    ];
    let batches = run(&pool, &plan(sql, &columns, &[], parameters)).unwrap();
    assert_eq!(
        column::<Decimal128Array>(&batches, 0).value(0),
        12_345_678_901_234_567_890_123_456_789_012_345_678
    );
    assert_eq!(
        column::<TimestampMicrosecondArray>(&batches, 1).value(0),
        1_772_359_200_250_000
    );
}

#[test]
fn exd_5_3_an_inconvertible_parameter_fails_without_executing() {
    let (pool, _) = pool("parameter", 1, 100);
    let parameters =
        json!([{"position": 1, "logical_type": {"kind": "date"}, "value": "2026-02-30"}]);
    let plan = plan(
        "SELECT $1 AS d",
        &[("d", json!({"kind": "date"}), true)],
        &[],
        parameters,
    );
    assert_eq!(
        run(&pool, &plan).unwrap_err(),
        ExecutionError::ParameterType
    );
}

#[test]
fn exd_5_4_the_result_is_delivered_in_batches_as_it_is_produced() {
    let (pool, _) = pool("streaming", 1, 100);
    let plan = simple(
        "SELECT range AS n FROM range(100000)",
        &[("n", bigint(), false)],
    );
    let batches = run(&pool, &plan).unwrap();
    assert!(batches.len() > 1, "{}", batches.len());
    assert_eq!(rows(&batches), 100_000);
}

#[test]
fn exd_5_5_the_types_of_the_result_are_those_of_the_contract() {
    let (pool, _) = pool("types", 1, 100);
    let sql = "SELECT CAST(1 AS HUGEINT) AS big, \
               CAST('a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11' AS UUID) AS id, \
               TIMESTAMPTZ '2026-01-01 00:00:00+00' AS at";
    let columns = [
        (
            "big",
            json!({"kind": "integer", "bits": 128, "signed": true}),
            true,
        ),
        ("id", json!({"kind": "uuid"}), true),
        (
            "at",
            json!({"kind": "timestamp", "precision": "us", "with_time_zone": true}),
            true,
        ),
    ];
    let batches = run(&pool, &plan(sql, &columns, &[], json!([]))).unwrap();
    let schema = batches[0].schema();
    assert_eq!(schema.field(0).data_type(), &DataType::Decimal256(39, 0));
    assert_eq!(schema.field(1).data_type(), &DataType::FixedSizeBinary(16));
    assert_eq!(
        schema.field(2).data_type(),
        &DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()))
    );
    assert_eq!(column::<Decimal256Array>(&batches, 0).value(0).as_i128(), 1);
    assert_eq!(
        column::<FixedSizeBinaryArray>(&batches, 1).value(0)[0],
        0xa0
    );
}

#[test]
fn exd_5_5_a_result_that_does_not_match_the_plan_is_refused() {
    let (pool, _) = pool("mismatch", 1, 100);
    let plan = simple("SELECT 'x' AS n", &[("n", integer(), false)]);
    assert_eq!(
        run(&pool, &plan).unwrap_err(),
        ExecutionError::ResultSchemaMismatch
    );
}

#[test]
fn exd_5_6_nan_leaves_as_nan() {
    let (pool, _) = pool("nan", 1, 100);
    let float = json!({"kind": "float", "bits": 64});
    let plan = simple("SELECT CAST('NaN' AS DOUBLE) AS f", &[("f", float, true)]);
    let batches = run(&pool, &plan).unwrap();
    let values = column::<Float64Array>(&batches, 0);
    assert!(values.value(0).is_nan());
    assert_eq!(values.null_count(), 0);
}

#[test]
fn exd_5_7_anything_but_a_single_read_query_is_refused() {
    let (pool, _) = pool("not-a-query", 1, 100);
    for sql in [
        "SELECT 1 AS n; SELECT 2 AS n",
        "CREATE TABLE t AS SELECT 1 AS n",
        "PRAGMA version",
    ] {
        let plan = simple(sql, &[("n", integer(), false)]);
        assert_eq!(
            run(&pool, &plan).unwrap_err(),
            ExecutionError::NotAQuery,
            "{sql}"
        );
    }
}

#[test]
fn exd_6_1_rows_over_the_maximum_are_rexe_01() {
    let (pool, _) = pool("rows", 1, 100);
    let before = pool.process_ids();
    let context = Context {
        limits: limits(Duration::from_secs(30), 10),
        ..Context::default()
    };
    let plan = simple(
        "SELECT range AS n FROM range(100)",
        &[("n", bigint(), false)],
    );
    let failure = run_in(&pool, &plan, &context).unwrap_err();
    assert_eq!(failure, ExecutionError::RowsExceeded);
    assert!(
        matches!(failure.code(), Some(FailureCode::Execution(code)) if code.text() == "REXE-01")
    );
    assert_eq!(pool.process_ids(), before);
}

#[test]
fn exd_6_2_time_over_the_limit_is_rexe_02() {
    let (pool, clock) = pool("time", 1, 100);
    let before = pool.process_ids();
    clock.step_each_reading(100);
    let context = Context {
        limits: limits(Duration::from_secs(1), 1_000_000),
        ..Context::default()
    };
    let plan = simple(LONG_QUERY, &[("n", bigint(), false)]);
    let failure = run_in(&pool, &plan, &context).unwrap_err();
    assert_eq!(failure, ExecutionError::TimeExceeded);
    assert!(
        matches!(failure.code(), Some(FailureCode::Execution(code)) if code.text() == "REXE-02")
    );
    assert_eq!(pool.process_ids(), before);
}

#[test]
fn exd_6_2_the_time_limit_also_holds_in_the_main_process() {
    let clock = Arc::new(HandClock::default());
    clock.step_each_reading(100);
    let engine = in_process("time-in-process", clock);
    let context = Context {
        limits: limits(Duration::from_secs(1), 1_000_000),
        ..Context::default()
    };
    let plan = simple(LONG_QUERY, &[("n", bigint(), false)]);
    assert_eq!(
        run_in_process(&engine, &plan, &context).unwrap_err(),
        ExecutionError::TimeExceeded
    );
}

#[test]
fn adm_10_3_a_stopped_pool_cancels_its_query_and_starts_no_process() {
    let (pool, _) = pool("stopped", 2, 100);
    let pool = std::sync::Arc::new(pool);
    let running = {
        let pool = std::sync::Arc::clone(&pool);
        let plan = simple(LONG_QUERY, &[("n", bigint(), false)]);
        std::thread::spawn(move || run(&pool, &plan))
    };
    std::thread::sleep(Duration::from_millis(300));
    pool.stop();
    assert!(!pool.has_ready_worker());
    assert_eq!(pool.process_ids(), Vec::<u32>::new());
    assert_eq!(
        running.join().unwrap().unwrap_err(),
        ExecutionError::Cancelled
    );
    let later = run(
        &pool,
        &simple("SELECT 1::BIGINT AS n", &[("n", bigint(), false)]),
    );
    assert_eq!(later.unwrap_err(), ExecutionError::WorkerLost);
}

#[test]
fn exd_6_3_cancelling_interrupts_the_query_in_the_engine() {
    let (pool, _) = pool("cancel", 1, 100);
    let before = pool.process_ids();
    let context = Context::default();
    let cancellation = context.cancellation.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        cancellation.cancel();
    });
    let plan = simple(LONG_QUERY, &[("n", bigint(), false)]);
    assert_eq!(
        run_in(&pool, &plan, &context).unwrap_err(),
        ExecutionError::Cancelled
    );
    canceller.join().unwrap();
    assert_eq!(pool.process_ids(), before);
}

#[cfg(unix)]
#[test]
fn exd_6_3_a_worker_that_does_not_confirm_is_terminated_and_replaced() {
    let (pool, clock) = pool("unconfirmed", 1, 100);
    let stuck = pool.process_ids()[0];
    let context = Context::default();
    let cancellation = context.cancellation.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let status = std::process::Command::new("kill")
            .args(["-STOP", &stuck.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
        cancellation.cancel();
    });
    clock.step_each_reading(100);
    let plan = simple(LONG_QUERY, &[("n", bigint(), false)]);
    assert_eq!(
        run_in(&pool, &plan, &context).unwrap_err(),
        ExecutionError::Cancelled
    );
    canceller.join().unwrap();
    let replaced = pool.process_ids();
    assert_eq!(replaced.len(), 1);
    assert_ne!(replaced[0], stuck);
}

#[test]
fn exd_6_4_exhausted_memory_and_temporary_disk_are_resources_exceeded() {
    let (pool, _) = pool("resources", 1, 100);
    let sql = "SELECT count(*) AS n FROM (SELECT DISTINCT range::VARCHAR || \
               repeat('x', 100) AS v FROM range(50000000))";
    let plan = simple(sql, &[("n", bigint(), false)]);
    assert_eq!(
        run(&pool, &plan).unwrap_err(),
        ExecutionError::ResourcesExceeded
    );
    let one = simple("SELECT 1 AS n", &[("n", integer(), false)]);
    assert_eq!(rows(&run(&pool, &one).unwrap()), 1);
}

#[test]
fn exd_6_5_a_raised_runtime_code_is_that_menura_code() {
    let (pool, _) = pool("runtime", 1, 100);
    let plan = simple(
        "SELECT CAST(error('RDER-01: the period is not complete') AS VARCHAR) AS x",
        &[("x", text(), true)],
    );
    let failure = run(&pool, &plan).unwrap_err();
    assert!(
        matches!(failure.code(), Some(FailureCode::Runtime(ref code)) if code.text() == "RDER-01"),
        "{failure:?}"
    );
}

#[test]
fn exd_6_5_any_other_engine_error_is_acc_exd_engine_error() {
    let (pool, _) = pool("engine-error", 1, 100);
    let plan = simple(
        "SELECT CAST('not a number' AS INTEGER) AS n",
        &[("n", integer(), true)],
    );
    let failure = run(&pool, &plan).unwrap_err();
    assert!(matches!(
        failure.code(),
        Some(FailureCode::Accipiter(code)) if code.text() == "ACC_EXD_ENGINE_ERROR"
    ));
}

#[test]
fn exd_6_6_the_original_message_goes_only_to_the_restricted_log() {
    let (pool, _) = pool("message", 1, 100);
    let plan = simple(
        "SELECT CAST('invented-value' AS INTEGER) AS n",
        &[("n", integer(), true)],
    );
    let failure = run(&pool, &plan).unwrap_err();
    assert!(!format!("{failure:?}").contains("invented-value"));
    let detail = failure.engine_message().unwrap().restricted_detail();
    assert!(detail.contains("invented-value"), "{detail}");
}

#[test]
fn rec_1_6_an_address_in_the_sql_is_never_called() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (pool, _) = pool("address", 1, 100);
    for scheme in ["http", "https"] {
        let sql = format!(
            "SELECT count(*)::INTEGER AS n FROM read_csv('{scheme}://127.0.0.1:{port}/x.csv')"
        );
        let plan = plan(&sql, &[("n", integer(), true)], &[], json!([]));
        assert!(run(&pool, &plan).is_err(), "{scheme}");
    }
    let accepted = listener.accept();
    assert!(
        matches!(&accepted, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the engine opened a connection"
    );
}
