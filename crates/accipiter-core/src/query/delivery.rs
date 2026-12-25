//! Stages 6 to 10 of a started request: obtain its result and pass it to the client, sign the
//! receipt, record the end and respond (REC-7, REC-8, REC-9, REC-11, REC-12), keeping the status
//! of the request and watching its cancellation mark (API-6.1, API-6.2).

mod ending;
mod obtaining;
mod passage;
mod retry;
mod turn;
mod watch;

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{CancelledBy, RequestOutcome, ResultFingerprinter};
use tokio::sync::mpsc;

use super::admission::{Admitted, Started};
use super::deliveries::DeliveryInProgress;
use super::progress::Progress;
use super::sharing::Sharing;
use super::stream::{ResultColumns, ResultItem, ResultStream};
use super::withdrawal::Withdrawal;
use super::{DataComponents, failures, records};
use ending::{cancelled, complete, end, failed};
use obtaining::{Obtaining, Stopped};
use passage::{InUse, Passage};
use watch::MarkWatch;

/// The batches held between the executor, the core and the door.
pub(super) const CHANNEL_CAPACITY: usize = 4;

/// Starts the delivery of `started`, whose status is `progress`, and returns its stream. The
/// delivery is `in_progress` until its request ended.
pub(super) fn start(
    components: Arc<DataComponents>,
    sharing: Arc<Sharing>,
    started: Started,
    progress: Progress,
    in_progress: DeliveryInProgress,
) -> ResultStream {
    let (items, receiver) = mpsc::channel(CHANNEL_CAPACITY);
    let withdrawal = Withdrawal::default();
    let columns = ResultColumns::new(started.admitted.plan.facts.result_schema.clone());
    let stream = ResultStream::new(
        started.admitted.received.request_id,
        columns.clone(),
        receiver,
        withdrawal.clone(),
    );
    let output = Output {
        items,
        columns,
        withdrawal,
    };
    tokio::spawn(async move {
        let in_use = deliver(&components, &sharing, started, progress, &output).await;
        drop(in_progress);
        in_use.release(&output.items).await;
    });
    stream
}

/// Where a delivery writes: the items of its stream and its columns; and its withdrawal.
struct Output {
    items: mpsc::Sender<ResultItem>,
    columns: ResultColumns,
    withdrawal: Withdrawal,
}

/// Delivers `started` to its end; returns the memory of the cache its client may still read.
async fn deliver(
    components: &Arc<DataComponents>,
    sharing: &Arc<Sharing>,
    started: Started,
    mut progress: Progress,
    output: &Output,
) -> InUse {
    let Started {
        admitted,
        fingerprinter,
        slot,
    } = started;
    let watch = MarkWatch::start(
        Arc::clone(&components.statuses),
        admitted.received.request_id,
        output.withdrawal.clone(),
    );
    let run = Run {
        components,
        sharing,
        items: &output.items,
        withdrawal: &output.withdrawal,
        watch: &watch,
    };
    let mut attempt = (admitted, fingerprinter);
    let (final_outcome, in_use) = loop {
        let (admitted, fingerprinter) = attempt;
        match run.attempt(admitted, fingerprinter, &mut progress).await {
            Attempted::Ended(outcome, in_use) => break (outcome, in_use),
            Attempted::Expired(previous) => {
                match retry::readmit(components, &previous, &output.items).await {
                    Ok(next) => {
                        let columns = next.0.plan.facts.result_schema.clone();
                        output.columns.replace(columns);
                        attempt = next;
                    }
                    Err(outcome) => break (outcome, InUse::default()),
                }
            }
        }
    };
    watch.stop();
    drop(slot);
    progress.end(final_outcome).await;
    in_use
}

/// How one attempt of a request ended.
enum Attempted {
    /// The request ended with this outcome; its client may still read this memory.
    Ended(RequestOutcome, InUse),
    /// The attempt ended with `ACC_EXD_VERSION_EXPIRED`, its end record is written, and the
    /// request is retried once (SES-7.5).
    Expired(Box<Admitted>),
}

/// What every attempt of one delivery shares.
struct Run<'a> {
    components: &'a Arc<DataComponents>,
    sharing: &'a Arc<Sharing>,
    items: &'a mpsc::Sender<ResultItem>,
    withdrawal: &'a Withdrawal,
    watch: &'a MarkWatch,
}

impl Run<'_> {
    /// Obtains the result of `started`, passes it and ends the attempt: with its receipt, its
    /// error, its cancellation, or a retry (SES-7.4, SES-7.5).
    async fn attempt(
        &self,
        started: Admitted,
        fingerprinter: Box<dyn ResultFingerprinter>,
        progress: &mut Progress,
    ) -> Attempted {
        let (components, items) = (self.components.as_ref(), self.items);
        let request_id = started.received.request_id;
        let mut passage = Passage::new(started.format, items, self.withdrawal);
        let obtaining = Obtaining {
            run: self,
            started: &started,
            passage: &mut passage,
            progress,
        };
        let outcome = match obtaining.result(fingerprinter).await {
            Ok(obtained) => complete(components, &started, &obtained, items).await,
            Err(Stopped::Failed(failure)) => {
                match retry::after_expiry(components, &started, passage.sent(), failure) {
                    retry::Expiry::Retry => {
                        let document = failures::code(ErrorCode::ExdVersionExpired, request_id);
                        let status = records::error_status(&document);
                        let _ = components.audit.record(&end(&started, status, None)).await;
                        return Attempted::Expired(Box::new(started));
                    }
                    retry::Expiry::Keep(failure) => {
                        failed(components, &started, failure.document(request_id), items).await
                    }
                }
            }
            Err(Stopped::ClientGone) => {
                cancelled(components, &started, CancelledBy::Client, items).await
            }
            Err(Stopped::Withdrawn) => {
                let by = self.watch.marked_by().unwrap_or(CancelledBy::Client);
                cancelled(components, &started, by, items).await
            }
        };
        Attempted::Ended(outcome, passage.into_in_use())
    }
}
