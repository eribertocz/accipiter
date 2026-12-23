//! Stages 7 to 10 of a started request: execute, pass the batches while the fingerprint is
//! computed, sign the receipt, record the end and respond (REC-8, REC-11, REC-12), keeping the
//! status of the request and watching its cancellation mark (API-6.1, API-6.2).

mod passage;
mod retry;
mod watch;

use std::sync::Arc;

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditEvent, Cancellation, CancelledBy, Execution, ExecutionFailure, ReceiptFacts,
    ReceiptFailure, RequestEnd, RequestOutcome, ResultFingerprinter, ResultSummary, Status,
    UtcTimestamp,
};
use tokio::sync::mpsc;

use super::admission::{Admitted, Started};
use super::deliveries::DeliveryInProgress;
use super::progress::Progress;
use super::stream::{ResultColumns, ResultItem, ResultStream};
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

/// Starts the delivery of `started`, whose status is `progress`, and returns its stream. The
/// delivery is `in_progress` until its request ended.
pub(super) fn start(
    components: Arc<DataComponents>,
    started: Started,
    progress: Progress,
    in_progress: DeliveryInProgress,
) -> ResultStream {
    let (items, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let cancellation = Cancellation::default();
    let columns = ResultColumns::new(started.admitted.plan.facts.result_schema.clone());
    let stream = ResultStream::new(
        started.admitted.received.request_id,
        columns.clone(),
        receiver,
        cancellation.clone(),
    );
    let output = Output {
        items,
        columns,
        cancellation,
    };
    tokio::spawn(async move {
        deliver(components, started, progress, output).await;
        drop(in_progress);
    });
    stream
}

/// Where a delivery writes: the items of its stream, its columns and its cancellation.
struct Output {
    items: mpsc::Sender<ResultItem>,
    columns: ResultColumns,
    cancellation: Cancellation,
}

async fn deliver(
    components: Arc<DataComponents>,
    started: Started,
    mut progress: Progress,
    output: Output,
) {
    let Output {
        items,
        columns,
        cancellation,
    } = output;
    let Started {
        admitted,
        fingerprinter,
        slot,
    } = started;
    let watch = MarkWatch::start(
        Arc::clone(&components.statuses),
        admitted.received.request_id,
        cancellation.clone(),
    );
    let mut attempt = (admitted, fingerprinter);
    let final_outcome = loop {
        let (admitted, fingerprinter) = attempt;
        let run = Run {
            components: &components,
            items: &items,
            cancellation: &cancellation,
            watch: &watch,
        };
        match run.attempt(admitted, fingerprinter, &mut progress).await {
            Attempted::Ended(outcome) => break outcome,
            Attempted::Expired(previous) => {
                match retry::readmit(&components, &previous, &items).await {
                    Ok(next) => {
                        columns.replace(next.0.plan.facts.result_schema.clone());
                        attempt = next;
                    }
                    Err(outcome) => break outcome,
                }
            }
        }
    };
    watch.stop();
    drop(slot);
    progress.end(final_outcome).await;
}

/// How one attempt of a request ended.
enum Attempted {
    /// The request ended with this outcome.
    Ended(RequestOutcome),
    /// The attempt ended with `ACC_EXD_VERSION_EXPIRED`, its end record is written, and the
    /// request is retried once (SES-7.5).
    Expired(Box<Admitted>),
}

/// What every attempt of one delivery shares.
struct Run<'a> {
    components: &'a Arc<DataComponents>,
    items: &'a mpsc::Sender<ResultItem>,
    cancellation: &'a Cancellation,
    watch: &'a MarkWatch,
}

impl Run<'_> {
    /// Executes `started`, passes its batches and ends it: with its receipt, its error, its
    /// cancellation, or a retry (SES-7.4, SES-7.5).
    async fn attempt(
        &self,
        started: Admitted,
        fingerprinter: Box<dyn ResultFingerprinter>,
        progress: &mut Progress,
    ) -> Attempted {
        let components = self.components.as_ref();
        let items = self.items;
        let request_id = started.received.request_id;
        let mut passage = Passage::new(fingerprinter, &started, self.cancellation.clone());
        let stage = timed(components, &started, Stage::Execute);
        let outcome = pass(
            &started,
            &mut passage,
            progress,
            items,
            self.cancellation.clone(),
        )
        .await;
        drop(stage);
        let outcome = match retry::after_expiry(components, &started, &passage, outcome) {
            retry::Expiry::Retry => {
                let document = failures::code(ErrorCode::ExdVersionExpired, request_id);
                let status = records::error_status(&document);
                let _ = components.audit.record(&end(&started, status, None)).await;
                return Attempted::Expired(Box::new(started));
            }
            retry::Expiry::Keep(outcome) => outcome,
        };
        let computed_at = components.clock.now_utc();
        let ending = match passage.ending(outcome, request_id) {
            Ending::Complete => passage.flush(items).await,
            other => other,
        };
        progress
            .delivered(passage.sent_rows(), passage.sent_bytes())
            .await;
        Attempted::Ended(match ending {
            Ending::Complete => complete(components, &started, &passage, computed_at, items).await,
            Ending::Failed(document) => failed(components, &started, document, items).await,
            Ending::Cancelled => {
                let by = if passage.client_gone() {
                    CancelledBy::Client
                } else {
                    self.watch.marked_by().unwrap_or(CancelledBy::Client)
                };
                cancelled(components, &started, by, items).await
            }
        })
    }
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
    let Some(receipt_facts) = receipt_facts(components, started, passage, computed_at) else {
        let document = failures::code(ErrorCode::Internal, request_id);
        return failed(components, started, document, items).await;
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
        Ok(_) => {
            count_usage(components, started);
            (ResultItem::Receipt(receipt), RequestOutcome::Succeeded)
        }
        Err(error) => {
            let document = failures::code(error.code(), request_id);
            let outcome = RequestOutcome::Failed(Box::new(document.clone()));
            (ResultItem::Error(document), outcome)
        }
    };
    let _ = items.send(item).await;
    outcome
}

/// Counts what `started`, which ended `ok`, asked for, when its purpose is `query` (DIS-4.4a).
fn count_usage(components: &DataComponents, started: &Admitted) {
    if started.received.purpose == Purpose::Query {
        let facts = &started.plan.facts;
        components.usage.count(&facts.metrics, &facts.dimensions);
    }
}

/// What the receipt of the complete result of `started` states (RCP-2.1): what was pinned, with
/// the facts of its manifest; `None` for a publication without them.
fn receipt_facts(
    components: &DataComponents,
    started: &Admitted,
    passage: &Passage,
    computed_at: UtcTimestamp,
) -> Option<ReceiptFacts> {
    let facts = &started.plan.facts;
    let manifest = started.publication.manifest()?;
    Some(ReceiptFacts {
        request_id: started.received.request_id,
        session_id: started.pinned.session_id.clone(),
        past_session: started.pinned.past_session,
        computed_at,
        delivered_at: components.clock.now_utc(),
        model: started.pinned.model.clone(),
        manifest_id: started.pinned.manifest_id.clone(),
        published_at: manifest.published_at.clone(),
        readable_until: manifest.readable_until,
        retention_ends_at: retention_end(started, components.audit_retention_days),
        tables_read: manifest.tables_read(&facts.tables_read).cloned().collect(),
        reference_time: started.pinned.reference_time.clone(),
        time_zone: started.pinned.time_zone.clone(),
        columns: facts.columns.clone(),
        rows: passage.rows(),
        fingerprint: passage.fingerprint(),
        dialect: facts.dialect.clone(),
        engine_version: started.executor.engine_version().to_owned(),
        start_record: started.start_record.clone(),
    })
}

/// The end of the retention of the audit log for the start record of `started` (RCP-2.8): the
/// start of its period, 00:00:00Z of the UTC day of its instant, plus `days` days of 86400 s
/// (decision 0101).
fn retention_end(started: &Admitted, days: std::num::NonZeroU32) -> UtcTimestamp {
    const DAY: i128 = 86_400 * 1_000_000_000;
    let instant = started.start_record.recorded_at.unix_nanoseconds();
    let period_start = instant.div_euclid(DAY) * DAY;
    UtcTimestamp::from_unix_nanoseconds(period_start + i128::from(days.get()) * DAY)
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
