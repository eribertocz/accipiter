//! Stages 6 to 10 of a started request: obtain its result and pass it to the client, sign the
//! receipt, record the end and respond (REC-7, REC-8, REC-9, REC-11, REC-12), keeping the status
//! of the request and watching its cancellation mark (API-6.1, API-6.2).

mod collected;
mod ending;
mod obtaining;
mod overflow;
mod passage;
mod patience;
mod retry;
mod turn;
mod watch;

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{RequestOutcome, ResultFingerprinter, Spools};

use super::admission::{Admitted, Started};
use super::deliveries::DeliveryInProgress;
use super::jobs::{Departure, Jobs, Moved};
use super::outlet::{Outlet, outlet};
use super::progress::Progress;
use super::sharing::Sharing;
use super::stream::{ResultColumns, ResultStream};
use super::withdrawal::Withdrawal;
use super::{DataComponents, failures, records};
use ending::{complete, end, failed, withdrawn};
use obtaining::{Obtaining, Stopped};
pub(super) use passage::JSON_MAXIMUM_ROWS;
use passage::{InUse, Passage};
use watch::MarkWatch;

/// What every delivery of a replica uses.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) components: Arc<DataComponents>,
    pub(super) sharing: Arc<Sharing>,
    /// The jobs, if the installation offers them.
    pub(super) jobs: Option<Arc<Jobs>>,
    /// Where the batches a client does not take in time wait (LIM-7.1). Without it, they wait for
    /// the client in memory, and so does the execution.
    pub(super) spools: Option<Arc<dyn Spools>>,
    /// The grace of [`super::ClientLimits`].
    pub(super) grace: Duration,
}

/// Starts the delivery of `started`, whose status is `progress`, and returns its stream. The
/// delivery is `in_progress` until its request ended.
pub(super) fn start(
    shared: Shared,
    started: Started,
    progress: Progress,
    in_progress: DeliveryInProgress,
) -> ResultStream {
    let (outlet, inlet) = outlet();
    let withdrawal = Withdrawal::default();
    let departure = Departure::default();
    let columns = ResultColumns::new(started.admitted.plan.facts.result_schema.clone());
    let stream = ResultStream::new(
        started.admitted.received.request_id,
        columns.clone(),
        inlet,
        withdrawal.clone(),
        started.admitted.received.dropped.clone(),
        departure.clone(),
    );
    let output = Output {
        outlet,
        columns,
        withdrawal,
        departure,
    };
    tokio::spawn(async move {
        let in_use = deliver(&shared, started, progress, &output).await;
        drop(in_progress);
        in_use.release(&output.outlet).await;
    });
    stream
}

/// Where a delivery writes: the items of its stream and its columns; its withdrawal, and whether
/// its answer left.
struct Output {
    outlet: Outlet,
    columns: ResultColumns,
    withdrawal: Withdrawal,
    departure: Departure,
}

/// Delivers `started` to its end; returns the memory of the cache its client may still read.
async fn deliver(
    shared: &Shared,
    started: Started,
    mut progress: Progress,
    output: &Output,
) -> InUse {
    let Started {
        admitted,
        fingerprinter,
        slot,
        hold,
    } = started;
    let watch = MarkWatch::start(
        Arc::clone(&shared.components.statuses),
        admitted.received.request_id,
        output.withdrawal.clone(),
    );
    let run = Run {
        components: &shared.components,
        sharing: &shared.sharing,
        jobs: shared.jobs.as_deref(),
        spools: shared.spools.as_ref(),
        grace: shared.grace,
        outlet: &output.outlet,
        withdrawal: &output.withdrawal,
        departure: &output.departure,
    };
    let mut attempt = (admitted, fingerprinter);
    let (final_outcome, in_use) = loop {
        let (admitted, fingerprinter) = attempt;
        match run.attempt(admitted, fingerprinter, &mut progress).await {
            Attempted::Ended(outcome, in_use) => break (outcome, in_use),
            Attempted::Moved(job) => {
                hold.became(&job).await;
                output.outlet.moved(job).await;
                return InUse::default();
            }
            Attempted::Expired(previous) => {
                match retry::readmit(&shared.components, &previous, &output.outlet).await {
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
    hold.ended(&final_outcome).await;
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
    /// The attempt ended with the timeout of its lane, its end record is written, and the request
    /// became this job (JOB-4.3a).
    Moved(Moved),
}

/// What every attempt of one delivery shares.
struct Run<'a> {
    components: &'a Arc<DataComponents>,
    sharing: &'a Arc<Sharing>,
    jobs: Option<&'a Jobs>,
    spools: Option<&'a Arc<dyn Spools>>,
    grace: Duration,
    outlet: &'a Outlet,
    withdrawal: &'a Withdrawal,
    departure: &'a Departure,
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
        let (components, outlet) = (self.components.as_ref(), self.outlet);
        let request_id = started.received.request_id;
        let mut passage = Passage::new(started.format, self);
        let obtaining = Obtaining {
            run: self,
            started: &started,
            passage: &mut passage,
            progress,
        };
        let result = obtaining.result(fingerprinter).await;
        passage.delete_spool().await;
        if let (Err(Stopped::Failed(failure)), Some(jobs)) = (&result, self.jobs)
            && let Some(job) = jobs
                .moved(&started, failure, self.departure, progress)
                .await
        {
            let status = records::error_status(&failure.document(request_id));
            let _ = components.audit.record(&end(&started, status, None)).await;
            return Attempted::Moved(job);
        }
        let outcome = match result {
            Ok(obtained) => complete(components, &started, &obtained, outlet).await,
            Err(Stopped::Failed(failure)) => {
                match retry::after_expiry(components, &started, passage.sent(), failure) {
                    retry::Expiry::Retry => {
                        let document = failures::code(ErrorCode::ExdVersionExpired, request_id);
                        let status = records::error_status(&document);
                        let _ = components.audit.record(&end(&started, status, None)).await;
                        return Attempted::Expired(Box::new(started));
                    }
                    retry::Expiry::Keep(failure) => {
                        failed(components, &started, failure.document(request_id), outlet).await
                    }
                }
            }
            Err(Stopped::Withdrawn) => {
                withdrawn(components, &started, self.withdrawal, outlet).await
            }
        };
        Attempted::Ended(outcome, passage.into_in_use())
    }
}
