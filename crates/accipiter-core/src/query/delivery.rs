//! Stages 7 to 10 of a started request: execute, pass the batches while the fingerprint is
//! computed, sign the receipt, record the end and respond (REC-8, REC-11, REC-12), keeping the
//! status of the request and watching its cancellation mark (API-6.1, API-6.2).

mod passage;
mod watch;

use std::sync::Arc;

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditEvent, Cancellation, CancelledBy, Execution, ExecutionFailure, ReceiptFacts,
    ReceiptFailure, RequestEnd, RequestOutcome, ResultSummary, Status, UtcTimestamp,
};
use tokio::sync::mpsc;

use super::admission::{Admitted, Started};
use super::progress::Progress;
use super::stream::{ResultItem, ResultStream};
use super::timings::{Stage, StageTimer};
use super::{DataComponents, failures, records};
use passage::Passage;
use watch::MarkWatch;

/// The batches held between the executor, the core and the door.
const CHANNEL_CAPACITY: usize = 4;

/// How a started request ended.
enum Ending {
    /// Every batch passed and the execution succeeded.
    Complete,
    /// It failed with this error.
    Failed(ErrorDocument),
    /// The client went away (REC-12.1), or its cancellation mark was read (API-6.2).
    Cancelled,
}

/// Starts the delivery of `started`, whose status is `progress`, and returns its stream.
pub(super) fn start(
    components: Arc<DataComponents>,
    started: Started,
    progress: Progress,
) -> ResultStream {
    let (items, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let cancellation = Cancellation::default();
    let stream = ResultStream::new(
        started.admitted.received.request_id,
        started.admitted.plan.facts.result_schema.clone(),
        receiver,
        cancellation.clone(),
    );
    tokio::spawn(deliver(components, started, progress, items, cancellation));
    stream
}

async fn deliver(
    components: Arc<DataComponents>,
    started: Started,
    mut progress: Progress,
    items: mpsc::Sender<ResultItem>,
    cancellation: Cancellation,
) {
    let Started {
        admitted: started,
        fingerprinter,
        slot,
    } = started;
    let request_id = started.received.request_id;
    let watch = MarkWatch::start(
        Arc::clone(&components.statuses),
        request_id,
        cancellation.clone(),
    );
    let mut passage = Passage::new(fingerprinter, &started, cancellation.clone());
    let stage = timed(&components, &started, Stage::Execute);
    let outcome = pass(&started, &mut passage, &mut progress, &items, cancellation).await;
    drop(stage);
    watch.stop();
    let computed_at = components.clock.now_utc();
    let ending = match passage.ending(outcome, request_id) {
        Ending::Complete => passage.flush(&items).await,
        other => other,
    };
    progress
        .delivered(passage.sent_rows(), passage.sent_bytes())
        .await;
    let final_outcome = match ending {
        Ending::Complete => complete(&components, &started, &passage, computed_at, &items).await,
        Ending::Failed(document) => failed(&components, &started, document, &items).await,
        Ending::Cancelled => {
            let by = if passage.client_gone() {
                CancelledBy::Client
            } else {
                watch.marked_by().unwrap_or(CancelledBy::Client)
            };
            cancelled(&components, &started, by, &items).await
        }
    };
    drop(slot);
    progress.end(final_outcome).await;
}

/// Runs the execution of `started` and passes its batches through `passage`, keeping
/// `progress`; returns the outcome of the execution.
async fn pass(
    started: &Admitted,
    passage: &mut Passage,
    progress: &mut Progress,
    items: &mpsc::Sender<ResultItem>,
    cancellation: Cancellation,
) -> Result<(), ExecutionFailure> {
    let (batches, mut received) = mpsc::channel(CHANNEL_CAPACITY);
    let execution = execute(started, batches, cancellation);
    while let Some(batch) = received.recv().await {
        passage
            .take(batch, items, started.received.request_id)
            .await;
        progress
            .delivered(passage.sent_rows(), passage.sent_bytes())
            .await;
    }
    execution
        .await
        .unwrap_or(Err(ExecutionFailure::Accipiter(ErrorCode::Internal)))
}

/// The end of a request that failed with `document`: the error to the client and the end
/// record with its exact code (REC-11.3).
async fn failed(
    components: &DataComponents,
    started: &Admitted,
    document: ErrorDocument,
    items: &mpsc::Sender<ResultItem>,
) -> RequestOutcome {
    let status = records::error_status(&document);
    let _ = items.send(ResultItem::Error(document.clone())).await;
    let _ = components.audit.record(&end(started, status, None)).await;
    RequestOutcome::Failed(Box::new(document))
}

/// The end of a cancelled request: `ACC_REC_CANCELLED` to a client still there, and the end
/// record with who cancelled it (REC-12.2).
async fn cancelled(
    components: &DataComponents,
    started: &Admitted,
    by: CancelledBy,
    items: &mpsc::Sender<ResultItem>,
) -> RequestOutcome {
    let document = failures::code(ErrorCode::RecCancelled, started.received.request_id);
    let _ = items.send(ResultItem::Error(document.clone())).await;
    let status = Status::Cancelled {
        code: ErrorCode::RecCancelled.text().into(),
        by,
    };
    let _ = components.audit.record(&end(started, status, None)).await;
    RequestOutcome::Cancelled(Box::new(document))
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
/// (REC-11.5, RCP-4.7). Returns how the request ended.
async fn complete(
    components: &DataComponents,
    started: &Admitted,
    passage: &Passage,
    computed_at: UtcTimestamp,
    items: &mpsc::Sender<ResultItem>,
) -> RequestOutcome {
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
    let receipt = match sign(components, started, &receipt_facts).await {
        Ok(receipt) => receipt,
        Err(failure) => {
            let document = failures::code(failure.code(), request_id);
            return failed(components, started, document, items).await;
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
    let (item, outcome) = match components
        .audit
        .record(&end(started, Status::Ok, Some(summary)))
        .await
    {
        Ok(_) => (ResultItem::Receipt(receipt), RequestOutcome::Succeeded),
        Err(error) => {
            let document = failures::code(error.code(), request_id);
            let outcome = RequestOutcome::Failed(Box::new(document.clone()));
            (ResultItem::Error(document), outcome)
        }
    };
    let _ = items.send(item).await;
    outcome
}

/// Stage 8: the receipt of `facts`, timed (AUD-3.1).
async fn sign(
    components: &DataComponents,
    started: &Admitted,
    facts: &ReceiptFacts,
) -> Result<SignedReceipt, ReceiptFailure> {
    let _stage = timed(components, started, Stage::Receipt);
    components.receipts.issue(facts).await
}

/// Starts timing `stage` of `started` (AUD-3.1).
fn timed(components: &DataComponents, started: &Admitted, stage: Stage) -> StageTimer {
    started.received.timings.start(stage, &components.clock)
}

/// The end record of a started request, with the time of each stage that started (AUD-3.1)
/// and the codes of the warnings of its plan (REC-11.3, REC-6.6).
fn end(started: &Admitted, status: Status, result: Option<ResultSummary>) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context: started.context.clone(),
        status,
        result,
        timings_ms: started.received.timings.milliseconds(),
        warnings: started.plan.facts.warnings.clone(),
    })
}
