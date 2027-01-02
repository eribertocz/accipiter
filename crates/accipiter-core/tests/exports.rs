//! The exports: a job whose result is a file with its receipt inside, and its download (JOB-5).

#![cfg(test)]

mod query_support;

use std::io::{Seek as _, Write as _};
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_core::{
    Collected, Collecting, ExportFormat, ExportSettings, Identity, JobSettings, ResultItem,
};
use accipiter_ports::{AuditEvent, EXPORTED_RECEIPT, JobPhase, Scope, Status};
use arrow::array::{AsArray, RecordBatch};
use arrow::datatypes::Int64Type;
use serde_json::json;

use query_support::{
    Behavior, Harness, JOBS, MemoryJobs, MemoryKeys, WITHIN, ends, idle, query_body, receipt,
    replica, request, someone, status,
};

const FORMATS: [ExportFormat; 2] = [ExportFormat::Parquet, ExportFormat::Arrow];

/// The caller of the tests, who may export and not use the background (JOB-5.1).
fn exporter() -> Identity {
    Identity {
        scopes: [Scope::Query, Scope::Export].into(),
        ..Harness::background()
    }
}

/// The export to `format` of `body` that `harness` creates, or the code that refused it.
fn create(harness: &Harness, body: &str, format: ExportFormat) -> Result<RequestId, String> {
    let received = harness.receive();
    let (caller, body) = (exporter(), request(body));
    let created = harness
        .path
        .create_export(&received, &caller, &body, format);
    let job = harness.runtime.block_on(created);
    let job = job.map_err(|error| error.code.as_str().to_owned())?;
    Ok(RequestId::parse(job.job_id.as_str()).unwrap())
}

/// What the exporter downloads of `job_id`.
fn download(harness: &Harness, job_id: RequestId) -> Result<(Collected, Vec<ResultItem>), String> {
    harness.collect_of(&exporter(), job_id, Collecting::File)
}

/// The bytes that `items` carry.
fn bytes(items: &[ResultItem]) -> Vec<u8> {
    let bytes = items.iter().filter_map(|item| match item {
        ResultItem::Bytes(bytes) => Some(bytes.as_slice()),
        _ => None,
    });
    bytes.collect::<Vec<_>>().concat()
}

/// The numbers of `batches`, and the receipt and the number of groups of the file `bytes`.
fn read(format: ExportFormat, bytes: &[u8]) -> (Vec<i64>, Option<String>, usize) {
    let mut file = temporary();
    file.write_all(bytes).unwrap();
    file.rewind().unwrap();
    let (batches, receipt, groups): (Vec<RecordBatch>, _, _) = match format {
        ExportFormat::Parquet => {
            use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
            let reader = ParquetRecordBatchReaderBuilder::try_new(file).unwrap();
            let metadata = reader.metadata().file_metadata().key_value_metadata();
            let receipt = metadata.unwrap().iter().find_map(|entry| {
                let is_it = entry.key == EXPORTED_RECEIPT;
                is_it.then(|| entry.value.clone().unwrap())
            });
            let groups = reader.metadata().num_row_groups();
            let batches = reader.build().unwrap().map(Result::unwrap).collect();
            (batches, receipt, groups)
        }
        ExportFormat::Arrow => {
            let reader = arrow::ipc::reader::FileReader::try_new(file, None).unwrap();
            let receipt = reader.custom_metadata().get(EXPORTED_RECEIPT).cloned();
            let groups = reader.num_batches();
            (reader.map(Result::unwrap).collect(), receipt, groups)
        }
    };
    let numbers = batches.iter().flat_map(|batch| {
        let column = batch.column(0).as_primitive::<Int64Type>();
        column.values().to_vec()
    });
    (numbers.collect(), receipt, groups)
}

/// A file that nothing else names.
fn temporary() -> std::fs::File {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("accipiter-export-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let mut options = std::fs::OpenOptions::new();
    let file = options.read(true).write(true).create_new(true).open(&path);
    let file = file.unwrap();
    // Windows removes no file that is open: there it stays in the temporary directory.
    let _ = std::fs::remove_file(path);
    file
}

// Covers: behavior/jobs/export.md#1
#[test]
fn job_5_3_rcp_7_1_rcp_7_2_rcp_7_3_the_file_carries_the_receipt_of_its_job() {
    for format in FORMATS {
        let store = Arc::new(MemoryJobs::default());
        let harness = replica(&store, &JOBS);
        harness
            .executor
            .set(Behavior::Rows(vec![vec![1, 2], vec![3]]));
        let job_id = create(&harness, &query_body(""), format).unwrap();
        harness.until(|| store.state(job_id) == "succeeded");
        let (collected, items) = download(&harness, job_id).unwrap();
        assert_eq!(collected, Collected::File(format));
        let (numbers, inside, _) = read(format, &bytes(&items));
        assert_eq!(numbers, [1, 2, 3]);
        let of_the_job = format!("receipt.{job_id}.fp:3:6");
        assert_eq!(inside, Some(of_the_job.clone()));
        // That of the download is another, which the file does not have.
        let of_the_download = receipt(&items).unwrap();
        assert_ne!(of_the_download, of_the_job);
        let kept = harness.kept.kept.lock().unwrap();
        assert!(kept.iter().any(|(request_id, _, _)| *request_id == job_id));
    }
}

// Covers: behavior/jobs/export.md#3
#[test]
fn job_5_4_each_download_has_its_own_record_of_its_purpose() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    for _ in 0..2 {
        download(&harness, job_id).unwrap();
    }
    harness.settle();
    let events = harness.audit.events();
    let starts = events.iter().filter_map(|event| match event {
        AuditEvent::RequestStart(start) => {
            let target = start.asked.as_ref().and_then(|asked| asked.target.clone());
            Some((start.context.request_id, target))
        }
        _ => None,
    });
    let starts: Vec<_> = starts.collect();
    let target = Some(job_id.to_string());
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[0], (job_id, None));
    assert_eq!((&starts[1].1, &starts[2].1), (&target, &target));
    assert_ne!(starts[1].0, starts[2].0);
    assert_eq!(ends(&harness, starts[1].0), [Status::Ok]);
}

#[test]
fn job_5_1_an_export_runs_in_the_background_and_has_no_result_but_its_file() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = create(&harness, &query_body(""), ExportFormat::Parquet).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    let events = harness.audit.events();
    let lane = events.iter().find_map(|event| match event {
        AuditEvent::RequestStart(start) => start.context.lane,
        _ => None,
    });
    assert_eq!(serde_json::to_value(lane).unwrap(), "background");
    let job = status(&harness, &exporter(), job_id).unwrap();
    assert_eq!(serde_json::to_value(job.kind).unwrap(), "export");
    let refused = harness.collect_as(&exporter(), job_id).unwrap_err();
    assert_eq!(refused, "ACC_JOB_NOT_FOUND");
    let page = harness.collect_of(&exporter(), job_id, Collecting::Page(1));
    assert_eq!(page.unwrap_err(), "ACC_JOB_NOT_FOUND");
    let other = harness.collect_of(&someone("other"), job_id, Collecting::File);
    assert_eq!(other.unwrap_err(), "ACC_JOB_NOT_FOUND");
}

#[test]
fn job_5_4_the_download_has_the_permissions_of_its_moment() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    *harness.compiler.cache_key.lock().unwrap() = Some("c".repeat(64));
    let refused = download(&harness, job_id).unwrap_err();
    assert_eq!(refused, "ACC_JOB_PERMISSIONS_CHANGED");
    assert!(store.parts.lock().unwrap().is_empty());
}

#[test]
fn job_3_6_a_file_that_lacks_a_part_is_not_delivered() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    store.parts.lock().unwrap().pop_first();
    let (_, items) = download(&harness, job_id).unwrap();
    assert_eq!(bytes(&items), Vec::<u8>::new());
    let code = query_support::error_code(&items);
    assert_eq!(code.as_deref(), Some("ACC_JOB_RESULT_CORRUPT"));
}

#[test]
fn job_5_2a_a_result_without_rows_is_a_file_with_its_columns() {
    for format in FORMATS {
        let store = Arc::new(MemoryJobs::default());
        let harness = replica(&store, &JOBS);
        harness.executor.set(Behavior::Rows(vec![]));
        let job_id = create(&harness, &query_body(""), format).unwrap();
        harness.until(|| store.state(job_id) == "succeeded");
        let (_, items) = download(&harness, job_id).unwrap();
        let (numbers, receipt, _) = read(format, &bytes(&items));
        assert_eq!(numbers, Vec::<i64>::new());
        assert!(receipt.is_some());
    }
}

#[test]
fn job_5_2a_a_large_file_is_written_in_groups_of_rows() {
    const ROWS: i64 = 500_000;
    const BATCHES: i64 = 20;
    for format in FORMATS {
        let store = Arc::new(MemoryJobs::default());
        let harness = replica(&store, &JOBS);
        *harness.limits.max_rows.lock().unwrap() = Some(1 << 40);
        // Numbers that no encoding makes small.
        let mix = |number: i64| number.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64.cast_signed()) >> 24;
        let rows = |batch: i64| (batch * ROWS..(batch + 1) * ROWS).map(mix).collect();
        harness
            .executor
            .set(Behavior::Rows((0..BATCHES).map(rows).collect()));
        let job_id = create(&harness, &query_body(""), format).unwrap();
        for _ in 0..60 {
            if store.phase(job_id).is_final() {
                break;
            }
            harness.pause(Duration::from_millis(500));
        }
        assert_eq!(store.state(job_id), "succeeded");
        let parts = store.parts.lock().unwrap().clone();
        assert!(parts.len() > 4, "{} parts", parts.len());
        assert!(parts.values().all(|part| part.len() <= 16 << 20));
        let file = parts.into_values().collect::<Vec<_>>().concat();
        let (numbers, _, groups) = read(format, &file);
        assert!(groups > 1, "{groups} groups");
        assert!(numbers.into_iter().eq((0..ROWS * BATCHES).map(mix)));
    }
}

// Covers: behavior/jobs/export.md#5a
#[test]
fn job_5_2b_an_interval_to_parquet_fails_before_the_engine_runs() {
    let interval = json!({"kind": "interval"});
    for logical_type in [
        interval.clone(),
        json!({"kind": "list", "element": interval}),
    ] {
        let store = Arc::new(MemoryJobs::default());
        let harness = replica(&store, &JOBS);
        *harness.compiler.column_type.lock().unwrap() = Some(logical_type);
        let job_id = create(&harness, &query_body(""), ExportFormat::Parquet).unwrap();
        harness.until(|| store.phase(job_id).is_final());
        assert_eq!(store.state(job_id), "failed");
        let refused = download(&harness, job_id).unwrap_err();
        assert_eq!(refused, "ACC_JOB_EXPORT_FORMAT");
        assert_eq!(harness.executor.executions(), 0);
        let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
        harness.until(|| store.phase(job_id).is_final());
        assert_eq!(harness.executor.executions(), 1);
    }
}

#[test]
fn job_5_5_an_export_has_maximums_of_its_own() {
    let exports = ExportSettings {
        max_rows: 7,
        ..JOBS.exports
    };
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JobSettings { exports, ..JOBS });
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(harness.executor.limits.lock().unwrap()[0].max_rows(), 7);
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.phase(job_id).is_final());
    assert_eq!(harness.executor.limits.lock().unwrap()[1].max_rows(), 100);
}

#[test]
fn job_5_5_a_file_is_kept_for_a_time_of_its_own() {
    let exports = ExportSettings {
        file_ttl: WITHIN * 3,
        ..JOBS.exports
    };
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JobSettings { exports, ..JOBS });
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    harness.clock.advance(WITHIN * 2);
    harness.pause(Duration::from_millis(50));
    assert!(download(&harness, job_id).is_ok());
    harness.clock.advance(WITHIN);
    assert_eq!(download(&harness, job_id).unwrap_err(), "ACC_JOB_EXPIRED");
}

#[test]
fn job_5_6_the_file_is_not_in_the_cache_of_results() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::versioned().with_jobs(&store, &JOBS);
    harness.start_jobs();
    let job_id = create(&harness, &query_body(""), ExportFormat::Arrow).unwrap();
    harness.until(|| store.state(job_id) == "succeeded");
    let (_, items) = download(&harness, job_id).unwrap();
    assert_ne!(bytes(&items).len(), 0);
    // At most the result itself, as that of any query: never the file.
    assert!(harness.cache.stored().len() <= 1);
    let JobPhase::Succeeded { result, .. } = store.phase(job_id) else {
        panic!("it succeeded");
    };
    assert_eq!(result.segments, []);
}

#[test]
fn job_2_8_a_key_gives_the_export_of_its_format_only() {
    let keys = Arc::new(MemoryKeys::default());
    let (harness, store) = idle(&JOBS);
    let harness = harness.with_keys(&keys);
    let body = query_body(r#", "idempotency_key": "k-1""#);
    let first = create(&harness, &body, ExportFormat::Arrow).unwrap();
    assert_eq!(create(&harness, &body, ExportFormat::Arrow), Ok(first));
    let conflict = "ACC_REC_IDEMPOTENCY_CONFLICT".to_owned();
    let other = create(&harness, &body, ExportFormat::Parquet);
    assert_eq!(other, Err(conflict.clone()));
    assert_eq!(
        harness.try_create(&exporter(), &body).unwrap_err(),
        conflict
    );
    assert_eq!(store.jobs.lock().unwrap().len(), 1);
}
