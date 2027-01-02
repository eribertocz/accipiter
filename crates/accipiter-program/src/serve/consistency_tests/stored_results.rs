//! The exports, the pages and the batches over the real stores and the real worker processes: the
//! file that the command `receipt verify` checks by itself (RCP-7.4), a set of pages while another
//! publication is adopted (JOB-6.1), and a batch that another replica collects (API-5.3).

use std::num::NonZeroU64;
use std::path::PathBuf;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_core::{Collecting, ExportFormat, ResultItem};
use accipiter_ports::{EXPORTED_RECEIPT, Identity, Scope};
use arrow::array::{ArrayRef, AsArray, RecordBatch, StringArray};
use arrow::ipc::reader::FileReader;
use arrow::ipc::writer::FileWriter;

use super::jobs::{hurry, on_disk, on_the_server};
use super::observe::{analyst, question, statuses};
use super::replica::Replica;
use super::run::{Kind, Run};
use super::{P1, P2, one_at_a_time};
use crate::command_line::ReceiptFiles;
use crate::receipt_verify;

/// The analyst, who may export.
fn exporter() -> Identity {
    Identity {
        scopes: [Scope::Query, Scope::Export].into(),
        ..analyst()
    }
}

/// The question of the cases, under `ticket` if there is one.
fn asked(ticket: Option<&SessionTicket>) -> Request {
    check_request(question(ticket).as_bytes(), RequestSizeLimit::DEFAULT).unwrap()
}

/// The question of the cases by day too, which has a row for each of its three orders.
fn by_day() -> Request {
    let by_status = r#"["orders.status"]"#;
    let question = question(None).replace(by_status, r#"["orders.status", "orders.order_date"]"#);
    check_request(question.as_bytes(), RequestSizeLimit::DEFAULT).unwrap()
}

/// What `replica` delivers of `collecting` of `job_id`.
async fn collected(
    replica: &Replica,
    job_id: RequestId,
    collecting: Collecting,
) -> Vec<ResultItem> {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let (requested, caller) = (job_id.to_string(), exporter());
    let collected = replica
        .path
        .collect(&received, &caller, (&requested, collecting), |_| true);
    let (_, mut stream) = collected.await.unwrap();
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    assert!(matches!(items.last(), Some(ResultItem::Receipt(_))));
    items
}

/// The file of the export of the question to `format`.
async fn exported(replica: &Replica, format: ExportFormat) -> Vec<u8> {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let (caller, request) = (exporter(), asked(None));
    let created = replica
        .path
        .create_export(&received, &caller, &request, format);
    let job_id = RequestId::parse(created.await.unwrap().job_id.as_str()).unwrap();
    super::jobs::until(replica, job_id, "succeeded").await;
    let items = collected(replica, job_id, Collecting::File).await;
    let bytes = items.into_iter().filter_map(|item| match item {
        ResultItem::Bytes(bytes) => Some(bytes),
        _ => None,
    });
    bytes.collect::<Vec<_>>().concat()
}

/// The Arrow file `bytes` with the first status changed, and its receipt as it was.
fn altered(bytes: Vec<u8>) -> Vec<u8> {
    let file = FileReader::try_new(std::io::Cursor::new(bytes), None).unwrap();
    let receipt = file.custom_metadata()[EXPORTED_RECEIPT].clone();
    let schema = file.schema();
    let mut writer = FileWriter::try_new(Vec::new(), &schema).unwrap();
    for (index, batch) in file.map(Result::unwrap).enumerate() {
        let mut columns = batch.columns().to_vec();
        let text = columns[0].as_string::<i32>().iter().enumerate();
        let text = text.map(|(row, value)| match (index, row) {
            (0, 0) => Some("another"),
            _ => value,
        });
        columns[0] = std::sync::Arc::new(text.collect::<StringArray>()) as ArrayRef;
        writer
            .write(&RecordBatch::try_new(batch.schema(), columns).unwrap())
            .unwrap();
    }
    writer.write_metadata(EXPORTED_RECEIPT, receipt);
    writer.finish().unwrap();
    writer.into_inner().unwrap()
}

// Covers: behavior/receipt/levels-and-functions.md#10a
#[test]
fn rcp_7_4_an_exported_file_is_verified_by_itself() {
    let Some(run) = on_disk("exports-disk") else {
        return;
    };
    let replica = run.replica_with("replica", hurry);
    replica_starts(&run, &replica);
    let place = std::env::temp_dir().join(format!("accipiter-verify-{}", std::process::id()));
    std::fs::create_dir_all(&place).unwrap();
    let keys = place.join("keys.json");
    let verified = |name: &str, bytes: &[u8]| {
        let result: PathBuf = place.join(name);
        std::fs::write(&result, bytes).unwrap();
        let printed = receipt_verify::run(&ReceiptFiles {
            receipt: None,
            keys: keys.clone(),
            result: Some(result),
        });
        (printed.text, printed.status)
    };
    let said = |word: &str| format!("signature: valid\nkey: in force\nfingerprint: {word}\n");
    let export = |format| run.runtime.block_on(exported(&replica, format));
    let parquet = export(ExportFormat::Parquet);
    // The first receipt records the key here (RCP-4.3).
    let key_set = run.runtime.block_on(replica.path.receipt_keys()).unwrap();
    // The receipts of these replicas have the clock of the test, which is behind that of the key.
    let mut key_set: serde_json::Value = serde_json::from_str(&key_set).unwrap();
    key_set["keys"][0]["accipiter_signs_from"] = "2020-01-01T00:00:00Z".into();
    std::fs::write(&keys, key_set.to_string()).unwrap();
    assert_eq!(verified("result.parquet", &parquet), (said("matches"), 0));
    let arrow = export(ExportFormat::Arrow);
    assert_eq!(verified("result.arrow", &arrow), (said("matches"), 0));
    let changed = altered(arrow);
    assert_eq!(verified("changed.arrow", &changed), (said("differs"), 1));
    std::fs::remove_dir_all(&place).unwrap();
}

/// Lets `replica` take the jobs, on the runtime of `run`.
fn replica_starts(run: &Run, replica: &Replica) {
    run.runtime.block_on(async { replica.path.start_jobs() });
}

// Covers: behavior/jobs/pages.md#1
#[test]
fn job_6_1_the_pages_of_a_set_are_of_the_publication_it_was_computed_on() {
    let Some(run) = on_disk("pages-disk") else {
        return;
    };
    let replica = run.replica_with("replica", hurry);
    replica_starts(&run, &replica);
    let create = || {
        let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
        let (caller, request) = (exporter(), by_day());
        let created = replica
            .path
            .create_pages(&received, &caller, &request, NonZeroU64::MIN);
        let set = run.runtime.block_on(created).unwrap();
        let job_id = RequestId::parse(set.job.job_id.as_str()).unwrap();
        (job_id, set.totals.unwrap())
    };
    let page = |job_id, number| {
        let collecting = Collecting::Page(number);
        statuses(
            &run.runtime
                .block_on(collected(&replica, job_id, collecting)),
        )
    };
    let (set, totals) = create();
    assert_eq!(totals, (3, 3));
    assert_eq!(page(set, 1), [P1]);
    run.publish(P2, Kind::Valid);
    run.read_pointer(&replica);
    for number in [2, 3] {
        assert_eq!(page(set, number), [P1]);
    }
    let (later, _) = create();
    assert_eq!(page(later, 1), [P2]);
}

/// A batch on `first`, whose result `last` gives too.
fn a_batch_is_collected_from(run: &Run, first: &Replica, last: &Replica) {
    let ticket = run.open_session(first);
    replica_starts(run, first);
    run.runtime.block_on(async {
        let received = first.path.receive(Door::Api, Purpose::Query).unwrap();
        let (caller, requests) = (exporter(), vec![asked(Some(&ticket)); 3]);
        let created = first.path.create_batch(&received, &caller, requests);
        for request_id in created.await.unwrap() {
            let rows = statuses(&collected(first, request_id, Collecting::Batch).await);
            assert!(!rows.is_empty() && rows.iter().all(|row| row == P1));
            let there = statuses(&collected(last, request_id, Collecting::Batch).await);
            assert_eq!(there, rows);
        }
    });
}

// Covers: doors/api/batch.md#6
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn api_5_3_another_replica_gives_the_results_of_a_batch() {
    let _turn = one_at_a_time();
    if let Some(run) = on_the_server("batch") {
        let (first, second) = (
            run.replica_with("first", hurry),
            run.replica_with("second", hurry),
        );
        a_batch_is_collected_from(&run, &first, &second);
    }
}

#[test]
fn api_5_3_a_replica_on_local_disk_gives_the_results_of_a_batch() {
    if let Some(run) = on_disk("batch-disk") {
        let replica = run.replica_with("only", hurry);
        a_batch_is_collected_from(&run, &replica, &replica);
    }
}
