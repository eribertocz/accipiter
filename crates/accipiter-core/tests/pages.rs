//! The sets of pages: one result computed once, read by page number (JOB-6).

#![cfg(test)]

mod query_support;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ExecutionCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_core::{Collected, Collecting, JobSettings, PageSet, ResultItem};
use accipiter_ports::{AuditEvent, ExecutionFailure, JobPhase, ManifestId, Status};
use arrow::array::AsArray;
use arrow::datatypes::Int64Type;
use query_support::{
    Behavior, Harness, JOBS, MANIFEST, MemoryJobs, MemoryKeys, NEWER_MANIFEST, batches, ends,
    identity, pinned_tables, publication_of, query_body, receipt, replica, request, someone,
    status,
};

const JSON: &str = r#", "result_format": "json""#;

/// The set of pages of `rows` rows of `body` that `harness` creates.
fn create(harness: &Harness, body: &str, rows: u64) -> Result<PageSet, String> {
    let (received, caller, body) = (harness.receive(), identity(), request(body));
    let rows = NonZeroU64::new(rows).unwrap();
    let created = harness.path.create_pages(&received, &caller, &body, rows);
    let created = harness.runtime.block_on(created);
    created.map_err(|error| error.code.as_str().to_owned())
}

/// The identifier of the job of `set`.
fn job_of(set: &PageSet) -> RequestId {
    RequestId::parse(set.job.job_id.as_str()).unwrap()
}

/// The page `number` of `job_id`.
fn page(
    harness: &Harness,
    job_id: RequestId,
    number: u64,
) -> Result<(Collected, Vec<ResultItem>), String> {
    harness.collect_of(&identity(), job_id, Collecting::Page(number))
}

/// The numbers of `batches`.
fn numbers<'a>(batches: impl IntoIterator<Item = &'a arrow::array::RecordBatch>) -> Vec<i64> {
    let numbers = batches.into_iter().flat_map(|batch| {
        let column = batch.column(0).as_primitive::<Int64Type>();
        column.values().to_vec()
    });
    numbers.collect()
}

/// A replica, whose queries give the numbers from 0 to 24 in batches of 7.
fn paged() -> (Harness, Arc<MemoryJobs>) {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let rows: Vec<i64> = (0..25).collect();
    let rows = rows.chunks(7).map(<[i64]>::to_vec).collect();
    harness.executor.set(Behavior::Rows(rows));
    (harness, store)
}

// Covers: behavior/jobs/pages.md#2
#[test]
fn job_6_4_job_6_5_rcp_3_7_the_pages_are_the_whole_result_and_say_so() {
    let (harness, _) = paged();
    let set = create(&harness, &query_body(""), 10).unwrap();
    assert_eq!((set.page_rows, set.totals), (10, Some((25, 3))));
    assert!(set.first_page.is_none(), "it asked for arrow");
    let job_id = job_of(&set);
    let mut all = Vec::new();
    for (number, rows) in [(1, 10), (2, 10), (3, 5)] {
        let (collected, items) = page(&harness, job_id, number).unwrap();
        let expected = Collected::Page {
            format: ResultFormat::Arrow,
            rows: 25,
            pages: 3,
        };
        assert_eq!(collected, expected);
        let read = numbers(batches(&items));
        assert_eq!(read.len(), rows);
        let issued = harness.receipts.issued.lock().unwrap();
        let facts = issued.last().unwrap();
        assert_eq!((facts.rows, facts.fingerprint.as_str()), (25, "fp:25:300"));
        let of_page = format!("fp:{rows}:{}", read.iter().sum::<i64>());
        assert_eq!(facts.page_fingerprint, Some(of_page));
        all.extend(read);
    }
    assert!(all.into_iter().eq(0..25));
    assert_eq!(harness.executor.executions(), 1);
}

// Covers: behavior/receipt/result-fingerprint.md#8
#[test]
fn rcp_3_7_only_the_receipt_of_a_page_has_the_fingerprint_of_one() {
    let (harness, store) = paged();
    let set = create(&harness, &query_body(""), 10).unwrap();
    harness.run(&query_body("")).1.unwrap();
    let job = harness.create(&query_body(""));
    harness.until(|| store.state(job) == "succeeded");
    harness.collect_as(&Harness::background(), job).unwrap();
    page(&harness, job_of(&set), 3).unwrap();
    let issued = harness.receipts.issued.lock().unwrap();
    let pages: Vec<_> = issued
        .iter()
        .map(|facts| facts.page_fingerprint.as_deref())
        .collect();
    assert_eq!(pages, [None, None, None, None, Some("fp:5:110")]);
}

// Covers: behavior/jobs/pages.md#1
#[test]
fn job_6_1_a_publication_between_two_pages_changes_none() {
    let (harness, _) = paged();
    let job_id = job_of(&create(&harness, &query_body(""), 10).unwrap());
    let (_, first) = page(&harness, job_id, 1).unwrap();
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, pinned_tables()));
    harness.executor.set(Behavior::Rows(vec![vec![99; 25]]));
    let (_, second) = page(&harness, job_id, 2).unwrap();
    assert!(numbers(batches(&first)).into_iter().eq(0..10));
    assert!(numbers(batches(&second)).into_iter().eq(10..20));
    let issued = harness.receipts.issued.lock().unwrap();
    let all = |facts: &accipiter_ports::ReceiptFacts| {
        facts.manifest_id.as_str() == MANIFEST && facts.fingerprint == "fp:25:300"
    };
    assert!(issued.iter().all(all));
}

// Covers: behavior/jobs/pages.md#3
#[test]
fn job_6_4_a_page_that_is_not_of_the_set_is_out_of_range() {
    let (harness, _) = paged();
    let job_id = job_of(&create(&harness, &query_body(""), 5).unwrap());
    assert!(page(&harness, job_id, 5).is_ok());
    for number in [0, 6, u64::MAX] {
        let refused = page(&harness, job_id, number).unwrap_err();
        assert_eq!(refused, "ACC_JOB_PAGE_OUT_OF_RANGE", "{number}");
    }
}

#[test]
fn job_6_4_a_set_without_rows_has_one_empty_page() {
    let (harness, _) = paged();
    harness.executor.set(Behavior::Rows(vec![]));
    let set = create(&harness, &query_body(JSON), 10).unwrap();
    assert_eq!(set.totals, Some((0, 1)));
    assert_eq!(set.first_page.as_ref().unwrap().batches, []);
    let (_, items) = page(&harness, job_of(&set), 1).unwrap();
    assert!(matches!(items.as_slice(), [ResultItem::Receipt(_)]));
    let refused = page(&harness, job_of(&set), 2).unwrap_err();
    assert_eq!(refused, "ACC_JOB_PAGE_OUT_OF_RANGE");
}

#[test]
fn job_6_2a_the_answer_of_a_set_in_json_has_its_first_page() {
    let (harness, store) = paged();
    let set = create(&harness, &query_body(JSON), 10).unwrap();
    let first = set.first_page.as_ref().unwrap();
    assert!(numbers(&first.batches).into_iter().eq(0..10));
    let job_id = job_of(&set);
    let receipt_of_job = format!("receipt.{job_id}.fp:25:300");
    assert_eq!(first.receipt.as_str(), receipt_of_job);
    let facts = harness.receipts.issued.lock().unwrap()[0].clone();
    assert_eq!(facts.page_fingerprint.as_deref(), Some("fp:10:45"));
    assert_eq!(store.state(job_id), "succeeded");
    assert_eq!(ends(&harness, job_id), [Status::Ok]);
    let job = status(&harness, &identity(), job_id).unwrap();
    assert_eq!(serde_json::to_value(job.kind).unwrap(), "pages");
    // It ran in the lane of its caller, whose turn it gave back.
    let events = harness.audit.events();
    let AuditEvent::RequestStart(start) = &events[0] else {
        panic!("{events:?}");
    };
    let lane = serde_json::to_value(start.context.lane).unwrap();
    assert_ne!(lane, "background");
    drop(set);
    harness.until(|| harness.limits.released.load(Ordering::SeqCst) == 1);
}

#[test]
fn job_6_2a_a_set_that_reaches_the_timeout_goes_on_as_a_job() {
    let (harness, store) = paged();
    let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    let fails = Behavior::Fail(vec![vec![1]], failure);
    harness.executor.sequence.lock().unwrap().push_back(fails);
    let set = create(&harness, &query_body(JSON), 10).unwrap();
    assert_eq!(set.totals, None);
    assert!(set.first_page.is_none());
    let job_id = job_of(&set);
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(harness.executor.executions(), 2);
    let timeout = Status::Error {
        code: ExecutionCode::TimeLimitExceeded.text().into(),
    };
    assert_eq!(ends(&harness, job_id), [timeout, Status::Ok]);
    let (_, items) = page(&harness, job_id, 1).unwrap();
    assert!(numbers(batches(&items)).into_iter().eq(0..10));
}

#[test]
fn job_2_2b_a_set_that_reaches_the_timeout_with_the_queue_full_fails() {
    let store = Arc::new(MemoryJobs::default());
    let settings = JobSettings {
        queue_length: 0,
        ..JOBS
    };
    let harness = replica(&store, &settings);
    let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let refused = create(&harness, &query_body(""), 10).err().unwrap();
    assert_eq!(refused, ExecutionCode::TimeLimitExceeded.text());
    assert!(store.jobs.lock().unwrap().is_empty());
}

#[test]
fn job_6_2_a_set_that_fails_leaves_no_job() {
    let (harness, store) = paged();
    let failure = ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded);
    harness.executor.set(Behavior::Fail(vec![vec![1]], failure));
    let refused = create(&harness, &query_body(""), 10).err().unwrap();
    assert_eq!(refused, ExecutionCode::ResultRowsExceeded.text());
    assert!(store.jobs.lock().unwrap().is_empty());
    assert!(store.parts.lock().unwrap().is_empty());
}

#[test]
fn rec_12_1_a_client_that_leaves_cancels_the_set_it_creates() {
    let (harness, store) = paged();
    harness.executor.set(Behavior::UntilCancelled);
    let (received, caller, body) = (harness.receive(), identity(), request(&query_body("")));
    let rows = NonZeroU64::new(10).unwrap();
    harness.runtime.block_on(async {
        let created = harness.path.create_pages(&received, &caller, &body, rows);
        let waited = tokio::time::timeout(Duration::from_millis(100), created);
        assert!(waited.await.is_err());
    });
    harness.until(|| harness.executor.cancelled.load(Ordering::SeqCst));
    harness.until(|| store.jobs.lock().unwrap().is_empty());
    let request_id = received.request_id;
    harness.until(|| !ends(&harness, request_id).is_empty());
    let [Status::Cancelled { .. }] = ends(&harness, request_id)[..] else {
        panic!("{:?}", ends(&harness, request_id));
    };
}

#[test]
fn rec_2_8_the_maximum_of_json_is_of_a_page_and_not_of_the_set() {
    let (harness, _) = paged();
    *harness.limits.max_rows.lock().unwrap() = Some(1_000_000);
    let many = (0..25_000).collect();
    harness.executor.set(Behavior::Rows(vec![many]));
    let set = create(&harness, &query_body(JSON), 10_000).unwrap();
    assert_eq!(set.totals, Some((25_000, 3)));
    let refused = create(&harness, &query_body(JSON), 10_001).err().unwrap();
    assert_eq!(refused, "ACC_REC_RESULT_FORMAT_TOO_LARGE");
}

#[test]
fn job_6_6_a_set_expires_without_use_and_at_most_after_its_longest_life() {
    let (harness, store) = paged();
    let job_id = job_of(&create(&harness, &query_body(""), 10).unwrap());
    // Each page delivered counts as its use.
    for _ in 0..8 {
        harness.clock.advance(Duration::from_mins(29));
        assert!(page(&harness, job_id, 2).is_ok());
    }
    // 232 minutes passed: the longest life is 240.
    harness.clock.advance(Duration::from_mins(8));
    assert_eq!(page(&harness, job_id, 2).unwrap_err(), "ACC_JOB_EXPIRED");
    harness.until(|| store.parts.lock().unwrap().is_empty());
    let unused = job_of(&create(&harness, &query_body(""), 10).unwrap());
    harness.clock.advance(Duration::from_mins(30));
    assert_eq!(page(&harness, unused, 1).unwrap_err(), "ACC_JOB_EXPIRED");
}

#[test]
fn job_6_6_another_replica_knows_the_use_of_a_set() {
    let (first, store) = paged();
    let second = replica(&store, &JOBS);
    let job_id = job_of(&create(&first, &query_body(""), 10).unwrap());
    for harness in [&first, &second] {
        harness.clock.advance(Duration::from_mins(20));
    }
    assert!(page(&first, job_id, 2).is_ok());
    for harness in [&first, &second] {
        harness.clock.advance(Duration::from_mins(20));
    }
    second.pause(Duration::from_millis(50));
    assert!(page(&second, job_id, 3).is_ok());
    assert!(matches!(store.phase(job_id), JobPhase::Succeeded { .. }));
}

#[test]
fn job_6_7_each_page_passes_the_checks_of_a_collection() {
    let (harness, store) = paged();
    let job_id = job_of(&create(&harness, &query_body(""), 10).unwrap());
    let whole = harness.collect_as(&identity(), job_id).unwrap_err();
    assert_eq!(whole, "ACC_JOB_NOT_FOUND");
    let other = harness.collect_of(&someone("other"), job_id, Collecting::Page(1));
    assert_eq!(other.unwrap_err(), "ACC_JOB_NOT_FOUND");
    *harness.compiler.cache_key.lock().unwrap() = Some("c".repeat(64));
    let refused = page(&harness, job_id, 1).unwrap_err();
    assert_eq!(refused, "ACC_JOB_PERMISSIONS_CHANGED");
    assert!(store.parts.lock().unwrap().is_empty());
    *harness.compiler.cache_key.lock().unwrap() = None;
    let job_id = job_of(&create(&harness, &query_body(""), 10).unwrap());
    harness
        .publication
        .withdraw(ManifestId::new(MANIFEST).unwrap());
    let refused = page(&harness, job_id, 1).unwrap_err();
    assert_eq!(refused, "ACC_SES_PUBLICATION_WITHDRAWN");
}

#[test]
fn job_2_8_a_repeated_creation_gives_the_same_set() {
    let keys = Arc::new(MemoryKeys::default());
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS).with_keys(&keys);
    harness.start_jobs();
    harness
        .executor
        .set(Behavior::Rows(vec![(0..25).collect()]));
    let body = query_body(&format!(r#"{JSON}, "idempotency_key": "k-1""#));
    let first = create(&harness, &body, 10).unwrap();
    let again = create(&harness, &body, 10).unwrap();
    assert_eq!(job_of(&again), job_of(&first));
    assert_eq!(again.totals, first.totals);
    let page = again.first_page.unwrap();
    assert!(numbers(&page.batches).into_iter().eq(0..10));
    let conflict = create(&harness, &body, 11).err().unwrap();
    assert_eq!(conflict, "ACC_REC_IDEMPOTENCY_CONFLICT");
    assert_eq!(store.jobs.lock().unwrap().len(), 1);
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn job_2_8_a_repeated_creation_gives_the_set_as_it_is_now() {
    let keys = Arc::new(MemoryKeys::default());
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS).with_keys(&keys);
    let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let body = query_body(&format!(r#"{JSON}, "idempotency_key": "k-1""#));
    let first = create(&harness, &body, 10).unwrap();
    // It waits for its turn in the background.
    let again = create(&harness, &body, 10).unwrap();
    assert_eq!(job_of(&again), job_of(&first));
    assert_eq!(again.totals, None);
    assert!(again.first_page.is_none());
    harness.executor.set(Behavior::Rows(vec![vec![1]]));
    harness.start_jobs();
    harness.until(|| store.state(job_of(&first)) == "succeeded");
    store.parts.lock().unwrap().clear();
    let corrupt = create(&harness, &body, 10).err().unwrap();
    assert_eq!(corrupt, "ACC_JOB_RESULT_CORRUPT");
}

#[test]
fn job_1_6_without_jobs_a_set_is_refused() {
    let refused = create(&Harness::new(), &query_body(""), 10).err().unwrap();
    assert_eq!(refused, "ACC_JOB_NOT_ENABLED");
}

#[test]
fn job_6_6_a_page_whose_use_cannot_be_written_is_delivered() {
    let (harness, store) = paged();
    let job_id = job_of(&create(&harness, &query_body(""), 10).unwrap());
    harness.clock.advance(Duration::from_mins(1));
    store.contended.store(true, Ordering::SeqCst);
    let (_, items) = page(&harness, job_id, 2).unwrap();
    assert!(numbers(batches(&items)).into_iter().eq(10..20));
    assert!(receipt(&items).is_some());
}

#[test]
fn api_6_1_a_set_has_the_status_of_a_request() {
    let (harness, _) = paged();
    let set = create(&harness, &query_body(""), 10).unwrap();
    let job_id = job_of(&set);
    let caller = identity();
    let read = harness.path.request_status(
        harness.receive().request_id,
        &caller,
        set.job.job_id.as_str(),
    );
    let read = harness.runtime.block_on(read).unwrap();
    assert_eq!(read.request_id, job_id);
    assert_eq!(read.state.name(), "succeeded");
    let (_, items) = page(&harness, job_id, 1).unwrap();
    assert!(receipt(&items).is_some());
}
