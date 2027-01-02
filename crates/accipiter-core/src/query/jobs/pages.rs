//! Creating a set of pages (JOB-6.2, JOB-6.2a): a request that computes its result once, in the
//! lane of its caller, and stores it. It goes on as a job when it reaches the timeout of that lane.

use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_contracts::documents::request::Request;
use accipiter_ports::{
    ConcurrencySlot, FoundJob, Identity, JobPhase, JobPlace, JobRecord, JobWork, RequestContext,
    StoredResult,
};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::super::idempotency::{Claiming, Hold};
use super::super::question::Question;
use super::super::refusal::Refusal;
use super::super::stream::{ResultItem, ResultStream};
use super::super::timings::Stage;
use super::super::{QueryPath, Received, failures, records};
use super::claim::Claim;
use super::collection::{Collected, Collecting, page_count, result_of};
use super::creation::{NewJob, Room, store_code};
use super::running::{Given, Left};
use super::taking::FirstPage;

/// A set of pages, as the request that creates it answers (JOB-6.2a).
pub struct PageSet {
    /// Its job.
    pub job: Job,
    /// The most rows of a page.
    pub page_rows: u64,
    /// The rows and the pages of its result, once it is computed.
    pub totals: Option<(u64, u64)>,
    /// Its first page, when it is computed and its request asked for `json`.
    pub first_page: Option<FirstPage>,
}

/// How the creation of a set went.
enum Begun {
    /// It runs.
    Runs(Running),
    /// The same key created this one before (JOB-2.8).
    Before(Box<Job>, Arc<ConcurrencySlot>),
}

/// The run of a set whose client waits for it.
struct Running {
    run: JoinHandle<Option<Left>>,
    hold: Hold,
    /// Dropped when the client goes away.
    client: oneshot::Sender<()>,
}

impl QueryPath {
    /// Creates the set of pages of at most `page_rows` rows of the result of `request`, that
    /// `identity` asks with `received`, whose identifier it takes, or gives the one that the same
    /// key created before.
    ///
    /// # Errors
    ///
    /// `ACC_JOB_NOT_ENABLED` without jobs (JOB-1.6), and the error of the first stage that fails.
    /// Each is recorded.
    pub async fn create_pages(
        self: &Arc<Self>,
        received: &Received,
        identity: &Identity,
        request: &Request,
        page_rows: NonZeroU64,
    ) -> Result<PageSet, Box<ErrorDocument>> {
        let mut context = records::context(received, Some(identity));
        let asked = (request, page_rows);
        let begun = self.begin_pages(received, identity, asked, &mut context);
        match begun.await {
            Ok(Begun::Runs(running)) => self.created_pages(received, page_rows, running).await,
            Ok(Begun::Before(job, slot)) => {
                let format = request.result_format;
                self.pages_before(received, identity, (&job, format), slot)
                    .await
            }
            Err(refusal) => Err(self.refuse_creation(received, refusal, context).await),
        }
    }

    /// The limits, the key and the pin of a set, and its run.
    async fn begin_pages(
        self: &Arc<Self>,
        received: &Received,
        identity: &Identity,
        (request, page_rows): (&Request, NonZeroU64),
        context: &mut RequestContext,
    ) -> Result<Begun, Refusal> {
        let request_id = received.request_id;
        let refused = |code| Refusal::from(failures::code(code, request_id));
        let jobs = self.jobs.as_ref();
        let jobs = jobs.ok_or_else(|| refused(ErrorCode::JobNotEnabled))?;
        let slot = self.limit(received, identity, true)?;
        let work = JobWork::Pages(page_rows);
        let hold = match self.claim_key(received, identity, (request, work)).await? {
            Claiming::Job(job) => return Ok(Begun::Before(job, slot)),
            // No execution is shared with a request whose body is another.
            Claiming::Alone | Claiming::Joined(_) => Hold::default(),
            Claiming::First(hold) => hold,
        };
        jobs.make_room(identity, request_id, Room::ForAResult)
            .await?;
        let question = Question::Client(Arc::new(request.clone()));
        let stage = self.time(received, Stage::Pin);
        let pin = question
            .pin(&self.components, identity, received, context)
            .await?;
        drop(stage);
        let new = NewJob {
            received,
            identity,
            request,
            pinned: &pin.facts,
            work,
        };
        let now = jobs.clock.now_utc();
        let (record, asked) = (
            new.record(JobPhase::Queued { since: now }, now),
            new.request(),
        );
        let claim = Claim::create(jobs, record, &asked).await;
        let claim = claim.map_err(|error| refused(store_code(error)))?;
        let (client, left) = oneshot::channel();
        let given = Given {
            asked: Some(asked),
            pin: Some(pin),
            received: Some(received.clone()),
            slot: Some(slot),
            left: Some(left),
        };
        let run = self.run_job(jobs, claim, (JobPlace::Caller, given));
        Ok(Begun::Runs(Running { run, hold, client }))
    }

    /// What the run of a new set gives its client.
    async fn created_pages(
        &self,
        received: &Received,
        page_rows: NonZeroU64,
        running: Running,
    ) -> Result<PageSet, Box<ErrorDocument>> {
        let request_id = received.request_id;
        let failed = |code| Box::new(failures::code(code, request_id));
        let Running { run, hold, client } = running;
        let left = run.await.ok().flatten();
        drop(client);
        let left = left.ok_or_else(|| failed(ErrorCode::Internal))?;
        let record = left.record;
        let record = record.ok_or_else(|| failed(ErrorCode::JobInterrupted))?;
        if let JobPhase::Stopped { error, .. } = record.phase {
            return Err(error);
        }
        let set = self.page_set(&record, page_rows, received)?;
        hold.became(&set.job).await;
        Ok(PageSet {
            first_page: left.first_page,
            ..set
        })
    }

    /// The set of the job of `record`, without its first page.
    fn page_set(
        &self,
        record: &JobRecord,
        page_rows: NonZeroU64,
        received: &Received,
    ) -> Result<PageSet, Box<ErrorDocument>> {
        let request_id = received.request_id;
        let failed = |code| Box::new(failures::code(code, request_id));
        let jobs = self.jobs.as_ref();
        let jobs = jobs.ok_or_else(|| failed(ErrorCode::JobNotEnabled))?;
        let totals = match &record.phase {
            JobPhase::Succeeded { result, .. } => Some(totals(result, page_rows)),
            _ => None,
        };
        Ok(PageSet {
            job: jobs.document(record, request_id)?,
            page_rows: page_rows.get(),
            totals,
            first_page: None,
        })
    }

    /// The set of `job`, which the same key created before, with its first page as a request of a
    /// page when it is in `json`.
    async fn pages_before(
        &self,
        received: &Received,
        identity: &Identity,
        (job, format): (&Job, Option<ResultFormat>),
        slot: Arc<ConcurrencySlot>,
    ) -> Result<PageSet, Box<ErrorDocument>> {
        let request_id = received.request_id;
        let job_id = job.job_id.as_str();
        let (_, found) = self.own_job(identity, job_id, request_id).await?;
        let FoundJob { record, .. } = &found;
        let JobWork::Pages(page_rows) = record.work else {
            return Err(Box::new(failures::code(ErrorCode::Internal, request_id)));
        };
        let mut set = self.page_set(record, page_rows, received)?;
        if !record.phase.is_final() {
            return Ok(set);
        }
        result_of(&found, request_id)?;
        if format == Some(ResultFormat::Json) {
            let collecting = (job_id, Collecting::Page(1));
            let collected = self
                .collect_in(received, identity, collecting, Ok(slot), |_: Collected| {
                    true
                })
                .await;
            let page = gathered(collected?.1).await?;
            self.keep_receipt(request_id, identity, &page.receipt)
                .await?;
            set.first_page = Some(page);
        }
        Ok(set)
    }
}

/// The rows and the pages of `result`.
fn totals(result: &StoredResult, page_rows: NonZeroU64) -> (u64, u64) {
    (result.rows, page_count(result.rows, page_rows))
}

/// The whole page of `stream`.
async fn gathered(mut stream: ResultStream) -> Result<FirstPage, Box<ErrorDocument>> {
    let mut batches = Vec::new();
    loop {
        match stream.next().await {
            Some(ResultItem::Batch(batch)) => batches.push(batch),
            Some(ResultItem::Receipt(receipt)) => {
                return Ok(FirstPage {
                    columns: stream.columns(),
                    batches,
                    receipt,
                });
            }
            Some(ResultItem::Error(document)) => return Err(Box::new(document)),
            Some(ResultItem::Moved(_) | ResultItem::Bytes(_)) | None => {
                let code = ErrorCode::Internal;
                return Err(Box::new(failures::code(code, stream.request_id())));
            }
        }
    }
}
