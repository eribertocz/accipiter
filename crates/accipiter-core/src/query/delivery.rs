//! Stages 7 to 10 of a started request: execute, pass the batches while the fingerprint is
//! computed, sign the receipt, record the end and respond (REC-8, REC-11, REC-12).

mod passage;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditEvent, Cancellation, CancelledBy, Execution, ExecutionFailure, ReceiptFacts, RequestEnd,
    ResultSummary, Status, UtcTimestamp,
};
use tokio::sync::mpsc;

use super::admission::{Admitted, Started};
use super::stream::{ResultItem, ResultStream};
use super::{DataComponents, failures, records};
use passage::Passage;

/// The batches held between the executor, the core and the door.
const CHANNEL_CAPACITY: usize = 4;

/// How a started request ended.
enum Ending {
    /// Every batch passed and the execution succeeded.
    Complete,
    /// It failed with this error.
    Failed(ErrorDocument),
    /// The client went away (REC-12.1).
    Cancelled,
}

/// Starts the delivery of `started` and returns its stream.
pub(super) fn start(components: Arc<DataComponents>, started: Started) -> ResultStream {
    let (items, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let cancellation = Cancellation::default();
    let stream = ResultStream::new(
        started.admitted.received.request_id,
        started.admitted.plan.facts.result_schema.clone(),
        receiver,
        cancellation.clone(),
    );
    tokio::spawn(deliver(components, started, items, cancellation));
    stream
}

async fn deliver(
    components: Arc<DataComponents>,
    started: Started,
    items: mpsc::Sender<ResultItem>,
    cancellation: Cancellation,
) {
    let Started {
        admitted: started,
        fingerprinter,
        slot,
    } = started;
    let request_id = started.received.request_id;
    let (batches, mut received) = mpsc::channel(CHANNEL_CAPACITY);
    let execution = execute(&started, batches, cancellation.clone());
    let mut passage = Passage::new(fingerprinter, &started, cancellation);
    while let Some(batch) = received.recv().await {
        passage.take(batch, &items, request_id).await;
    }
    let outcome = execution
        .await
        .unwrap_or(Err(ExecutionFailure::Accipiter(ErrorCode::Internal)));
    let computed_at = components.clock.now_utc();
    let ending = match passage.ending(outcome, request_id) {
        Ending::Complete => passage.flush(&items).await,
        other => other,
    };
    let status = match ending {
        Ending::Complete => {
            complete(&components, &started, &passage, computed_at, &items).await;
            drop(slot);
            return;
        }
        Ending::Failed(document) => {
            let status = records::error_status(&document);
            let _ = items.send(ResultItem::Error(document)).await;
            status
        }
        Ending::Cancelled => Status::Cancelled {
            code: ErrorCode::RecCancelled.text().into(),
            by: CancelledBy::Client,
        },
    };
    let _ = components.audit.record(&end(&started, status, None)).await;
    drop(slot);
}

/// Runs the executor on a blocking thread; its batches come through `batches`. If the core
/// stops taking them, the execution is cancelled (REC-12.1).
fn execute(
    started: &Admitted,
    batches: mpsc::Sender<arrow::array::RecordBatch>,
    cancellation: Cancellation,
) -> tokio::task::JoinHandle<Result<(), ExecutionFailure>> {
    let executor = Arc::clone(&started.executor);
    let plan = started.plan.clone();
    let publication = started.publication.clone();
    let limits = started.limits;
    tokio::task::spawn_blocking(move || {
        let execution = Execution {
            plan: &plan,
            publication: &publication,
            limits: &limits,
            cancellation: &cancellation,
        };
        executor.execute(&execution, &mut |batch| {
            if batches.blocking_send(batch).is_err() {
                cancellation.cancel();
            }
        })
    })
}

/// Stages 8 to 10 of a complete result: the receipt, then the end record, then the receipt to
/// the client. Without either, the result ends with an explicit error and no receipt
/// (REC-11.5, RCP-4.7).
async fn complete(
    components: &DataComponents,
    started: &Admitted,
    passage: &Passage,
    computed_at: UtcTimestamp,
    items: &mpsc::Sender<ResultItem>,
) {
    let request_id = started.received.request_id;
    let facts = &started.plan.facts;
    let receipt_facts = ReceiptFacts {
        request_id,
        computed_at,
        delivered_at: components.clock.now_utc(),
        model: started.pinned.model.clone(),
        manifest_id: started.pinned.manifest_id.clone(),
        tables_read: facts.tables_read.clone(),
        reference_time: started.pinned.reference_time.clone(),
        time_zone: started.pinned.time_zone.clone(),
        columns: facts.columns.clone(),
        rows: passage.rows(),
        fingerprint: passage.fingerprint(),
        dialect: facts.dialect.clone(),
        engine_version: started.executor.engine_version().to_owned(),
        start_record: started.start_record.clone(),
    };
    let receipt = match components.receipts.issue(&receipt_facts).await {
        Ok(receipt) => receipt,
        Err(failure) => {
            let document = failures::code(failure.code(), request_id);
            let status = records::error_status(&document);
            let _ = items.send(ResultItem::Error(document)).await;
            let _ = components.audit.record(&end(started, status, None)).await;
            return;
        }
    };
    let summary = ResultSummary {
        rows: passage.rows(),
        bytes: passage.bytes(),
        cache: false,
        result_fingerprint: receipt_facts.fingerprint.clone(),
        receipt_id: request_id.to_string(),
        shared_execution: false,
    };
    let item = match components
        .audit
        .record(&end(started, Status::Ok, Some(summary)))
        .await
    {
        Ok(_) => ResultItem::Receipt(receipt),
        Err(error) => ResultItem::Error(failures::code(error.code(), request_id)),
    };
    let _ = items.send(item).await;
}

/// The end record of a started request, with the codes of the warnings of its plan
/// (REC-11.3, REC-6.6).
fn end(started: &Admitted, status: Status, result: Option<ResultSummary>) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context: started.context.clone(),
        status,
        result,
        timings_ms: std::collections::BTreeMap::new(),
        warnings: started.plan.facts.warnings.clone(),
    })
}
