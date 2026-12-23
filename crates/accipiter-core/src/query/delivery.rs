//! Stages 7 to 10 of a started request: execute, pass the batches while the fingerprint is
//! computed, sign the receipt, record the end and respond (REC-8, REC-11, REC-12), keeping the
//! status of the request and watching its cancellation mark (API-6.1, API-6.2).

mod ending;
mod passage;
mod retry;
mod watch;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    Cancellation, CancelledBy, Execution, ExecutionFailure, RequestOutcome, ResultFingerprinter,
};
use tokio::sync::mpsc;

use super::admission::{Admitted, Started};
use super::deliveries::DeliveryInProgress;
use super::progress::Progress;
use super::stream::{ResultColumns, ResultItem, ResultStream};
use super::timings::Stage;
use super::{DataComponents, failures, records};
use ending::{cancelled, complete, end, failed, timed};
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
