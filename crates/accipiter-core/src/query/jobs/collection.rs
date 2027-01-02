//! Collecting the result of a job (JOB-3): a request of its own, whose question is compiled again
//! with the permissions of the token that collects, and whose data is the stored result.

use std::num::NonZeroU64;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::telemetry::RESTRICTED_TARGET;
use accipiter_ports::{
    ActiveModel, ConcurrencySlot, ExportFormat, FoundJob, Identity, JobPhase, JobPin, JobWork,
    StoreError, StoredResult, UtcTimestamp,
};

use super::super::admission::Admission;
use super::super::idempotency::Hold;
use super::super::pinning::Pin;
use super::super::question::{CollectedJob, Question, Taken};
use super::super::records::PinnedFacts;
use super::super::refusal::Refusal;
use super::super::stream::ResultStream;
use super::super::{DataComponents, QueryPath, Received, failures};
use super::status::as_of;
use super::{ATTEMPTS, Jobs, after};

/// The `retry_after_seconds` of a result that is not there yet (JOB-3.3a).
pub(super) const NOT_READY_RETRY_SECONDS: u64 = 1;

/// How long a result is kept for one who reads it, since it last said so.
const READ_FOR: Duration = Duration::from_mins(5);

/// How long before the end of that time it says so again.
const READ_AGAIN: Duration = Duration::from_mins(3);

/// What a request collects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collecting {
    /// The result of a job (JOB-3.1).
    Job,
    /// The file of an export (JOB-5.4).
    File,
    /// The page of this number of a set (JOB-6.7).
    Page(u64),
    /// The result of a request of a batch, which it waits for (API-5.3).
    Batch,
}

impl Collecting {
    /// Whether the result of `work` is collected so.
    const fn takes(self, work: JobWork) -> bool {
        matches!(
            (self, work),
            (Self::Job, JobWork::Query)
                | (Self::File, JobWork::Export(_))
                | (Self::Page(_), JobWork::Pages(_))
                | (Self::Batch, JobWork::Batch)
        )
    }

    /// The code of one that does not exist.
    const fn not_found(self) -> ErrorCode {
        match self {
            Self::Job | Self::File | Self::Page(_) => ErrorCode::JobNotFound,
            Self::Batch => ErrorCode::RecRequestNotFound,
        }
    }
}

/// What a collection delivers, which a door writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collected {
    /// A whole result in this format.
    Result(ResultFormat),
    /// A file, whose bytes are the items [`super::super::ResultItem::Bytes`] of the stream.
    File(ExportFormat),
    /// A page in this format.
    Page {
        /// The format.
        format: ResultFormat,
        /// The rows of the whole result.
        rows: u64,
        /// The pages of the set.
        pages: u64,
    },
}

/// The pages of `page_rows` rows of a result of `rows`: one, empty, without rows (JOB-6.4).
pub(super) fn page_count(rows: u64, page_rows: NonZeroU64) -> u64 {
    rows.div_ceil(page_rows.get()).max(1)
}

impl QueryPath {
    /// Delivers to `identity` what it is `collecting` of its job `requested`, with the record and
    /// the receipt of `received` (JOB-3.3), once its permissions are still those that computed it
    /// (JOB-3.2), when `accepts` takes what it delivers; and says what that is.
    ///
    /// # Errors
    ///
    /// The error of a limit; `ACC_JOB_NOT_FOUND`, or `ACC_REC_REQUEST_NOT_FOUND` for a batch, for
    /// one of another user, for one that does not exist or is not collected so, and without jobs;
    /// `ACC_JOB_NOT_READY`; `ACC_JOB_PAGE_OUT_OF_RANGE`; `ACC_API_NOT_ACCEPTABLE`; the error of a
    /// job that failed or was cancelled; `ACC_JOB_EXPIRED`; `ACC_JOB_PERMISSIONS_CHANGED`; the code
    /// of a withdrawn publication (JOB-3.5); or that of a document that cannot be read. Each is
    /// recorded.
    pub async fn collect(
        &self,
        received: &Received,
        identity: &Identity,
        (requested, collecting): (&str, Collecting),
        accepts: impl Fn(Collected) -> bool,
    ) -> Result<(Collected, ResultStream), Box<ErrorDocument>> {
        let slot = match collecting {
            Collecting::Batch => self.batch_turn(received, identity, requested).await,
            _ => self.limit(received, identity, true),
        };
        self.collect_in(received, identity, (requested, collecting), slot, accepts)
            .await
    }

    /// As [`QueryPath::collect`], with the simultaneous request `slot` of its user, if the limits
    /// gave it.
    pub(super) async fn collect_in(
        &self,
        received: &Received,
        identity: &Identity,
        collecting: (&str, Collecting),
        slot: Result<Arc<ConcurrencySlot>, Box<ErrorDocument>>,
        accepts: impl Fn(Collected) -> bool,
    ) -> Result<(Collected, ResultStream), Box<ErrorDocument>> {
        let found = match slot {
            Ok(slot) => {
                let found = self.found(received, identity, collecting, accepts).await;
                found.map(|found| (slot, found))
            }
            Err(document) => Err(document),
        };
        let (job_id, collected, admission) = match found {
            Ok((slot, (job_id, collected, question))) => {
                let admission = Admission::Runs(slot, question, Hold::default());
                (Some(job_id), Some(collected), Ok(admission))
            }
            Err(document) => (None, None, Err(Refusal::from(document))),
        };
        let collected = collected.unwrap_or(Collected::Result(ResultFormat::Arrow));
        let admission = async { admission };
        match self.run_admitted(received, identity, admission).await {
            Ok(stream) => Ok((collected, stream)),
            Err(refused) => {
                let document = self.refuse(received, *refused).await;
                let changed = ErrorCode::JobPermissionsChanged;
                if let (Some(job_id), Some(jobs)) = (job_id, &self.jobs)
                    && document.code.as_str() == changed.text()
                {
                    jobs.withdraw_result(job_id, changed).await;
                }
                Err(document)
            }
        }
    }

    /// The stored result of the job `requested` of `identity`, as a question over what the job
    /// pinned.
    async fn found(
        &self,
        received: &Received,
        identity: &Identity,
        (requested, collecting): (&str, Collecting),
        accepts: impl Fn(Collected) -> bool,
    ) -> Result<(RequestId, Collected, Question), Box<ErrorDocument>> {
        let reading = received.request_id;
        let refused = |code| Box::new(failures::code(code, reading));
        let owned = self.owned(identity, requested, (reading, collecting));
        let (jobs, found) = owned.await?;
        let job_id = found.record.job_id;
        let result = result_of(&found, reading)?;
        let publication = &self.components.publication;
        let manifest_id = found.record.manifest_id.as_ref();
        if manifest_id.is_some_and(|manifest_id| publication.is_withdrawn(manifest_id)) {
            let code = ErrorCode::SesPublicationWithdrawn;
            jobs.withdraw_result(job_id, code).await;
            return Err(refused(code));
        }
        let failed = |error: StoreError| refused(error.code());
        jobs.keep_reading(job_id).await.map_err(failed)?;
        let request = jobs.store.request(job_id).await;
        let request = request
            .map_err(failed)?
            .ok_or_else(|| refused(ErrorCode::JobResultCorrupt))?;
        let format = request.request.result_format.unwrap_or(ResultFormat::Arrow);
        let taken = taken(collecting, found.record.work, &result, format);
        let (collected, taken) = taken.ok_or_else(|| refused(ErrorCode::JobPageOutOfRange))?;
        if !accepts(collected) {
            return Err(refused(ErrorCode::ApiNotAcceptable));
        }
        let pin = pin_again(&self.components, &request.pin, reading).await?;
        let stored = CollectedJob {
            job_id,
            result,
            taken,
            page_fingerprint: OnceLock::new(),
        };
        let question = Question::Stored(Arc::new(request.request), Arc::new(pin), Arc::new(stored));
        Ok((job_id, collected, question))
    }

    /// The job `requested` of `identity`, which `collecting` takes.
    ///
    /// # Errors
    ///
    /// The code of one that does not exist, or of the store.
    pub(super) async fn owned(
        &self,
        identity: &Identity,
        requested: &str,
        (reading, collecting): (RequestId, Collecting),
    ) -> Result<(&Arc<Jobs>, FoundJob), Box<ErrorDocument>> {
        let takes = |work| collecting.takes(work);
        self.find_own(
            identity,
            requested,
            (reading, collecting.not_found()),
            takes,
        )
        .await
    }
}

/// What `collecting` takes of `result`, of a job of `work` whose request asked for `format`; `None`
/// for a page that the set does not have.
fn taken(
    collecting: Collecting,
    work: JobWork,
    result: &StoredResult,
    format: ResultFormat,
) -> Option<(Collected, Taken)> {
    match (collecting, work) {
        (Collecting::File, JobWork::Export(format)) => Some((Collected::File(format), Taken::File)),
        (Collecting::Page(number), JobWork::Pages(page_rows)) => {
            let pages = page_count(result.rows, page_rows);
            let before = number.checked_sub(1).filter(|before| *before < pages)?;
            let first = before.checked_mul(page_rows.get())?;
            let rows = page_rows.get().min(result.rows.saturating_sub(first));
            let collected = Collected::Page {
                format,
                rows: result.rows,
                pages,
            };
            Some((collected, Taken::Page { first, rows }))
        }
        _ => Some((Collected::Result(format), Taken::Rows)),
    }
}

/// The result of `found`, or why there is none (JOB-3.3a, JOB-3.4), answering `reading`.
pub(super) fn result_of(
    found: &FoundJob,
    reading: RequestId,
) -> Result<StoredResult, Box<ErrorDocument>> {
    let code = match &found.record.phase {
        JobPhase::Succeeded { result, .. } => return Ok(result.clone()),
        JobPhase::Queued { .. } | JobPhase::Running(_) => {
            let error = AccipiterError::new(ErrorCode::JobNotReady, reading)
                .with_retry_after_seconds(NOT_READY_RETRY_SECONDS);
            return Err(Box::new(failures::document(error, reading)));
        }
        JobPhase::Stopped { error, .. } => {
            return Err(Box::new(ErrorDocument {
                request_id: reading.into(),
                ..error.as_ref().clone()
            }));
        }
        JobPhase::Expired { code, .. } => *code,
    };
    Err(Box::new(failures::code(code, reading)))
}

/// What a job pinned, read again: its model, its publication with the manifest and the catalog
/// documents, whether an execution can still read it or not (JOB-1.2, JOB-3.2).
///
/// # Errors
///
/// The code of the registry or of the lookup that cannot be read, answering `request_id`.
pub(super) async fn pin_again(
    components: &DataComponents,
    pin: &JobPin,
    request_id: RequestId,
) -> Result<Pin, Box<ErrorDocument>> {
    let regeneration = &components.regeneration;
    let content = regeneration.model_versions.model_content(&pin.model).await;
    let content = content.map_err(|error| Box::new(failures::code(error.code(), request_id)))?;
    let listed = regeneration
        .adoptions
        .by_manifest_id(&pin.manifest_id)
        .await;
    let listed = listed.map_err(|error| {
        tracing::warn!(target: RESTRICTED_TARGET, %request_id, ?error, "publication not read");
        Box::new(failures::code(ErrorCode::OpsStorageUnavailable, request_id))
    })?;
    let listed =
        listed.ok_or_else(|| Box::new(failures::code(ErrorCode::ExdVersionExpired, request_id)))?;
    let epoch = UtcTimestamp::from_unix_nanoseconds(0);
    Ok(Pin {
        model: ActiveModel::new(pin.model.clone(), epoch, content),
        publication: listed.publication().clone(),
        facts: PinnedFacts {
            session_id: pin.session_id.clone(),
            past_session: pin.past_session,
            model: pin.model.clone(),
            manifest_id: pin.manifest_id.clone(),
            reference_time: pin.reference_time.clone(),
            time_zone: pin.time_zone.clone(),
        },
    })
}

impl Jobs {
    /// Says that the result of `job_id` is being read, so that it is not removed for its age until
    /// some minutes from now (JOB-3.4). It writes only when it last did so some time ago.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store does not answer.
    pub(in crate::query) async fn keep_reading(&self, job_id: RequestId) -> Result<(), StoreError> {
        for _ in 0..ATTEMPTS {
            let now = self.clock.now_utc();
            let Some(mut found) = self.store.find(job_id).await? else {
                return Ok(());
            };
            found.record = as_of(found.record, now);
            let (JobPhase::Succeeded { read_until, .. } | JobPhase::Expired { read_until, .. }) =
                &mut found.record.phase
            else {
                return Ok(());
            };
            if read_until.is_some_and(|until| until > after(now, READ_AGAIN)) {
                return Ok(());
            }
            *read_until = Some(after(now, READ_FOR));
            let phase = found.record.phase.clone();
            if self.replace(&found, phase).await? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Says that a page of the set `job_id` was delivered now, which its expiry counts from
    /// (JOB-6.6). It writes at most once a second.
    pub(in crate::query) async fn page_delivered(&self, job_id: RequestId) {
        for _ in 0..ATTEMPTS {
            let Ok(Some(found)) = self.store.find(job_id).await else {
                return;
            };
            let mut phase = found.record.phase.clone();
            let JobPhase::Succeeded { result, .. } = &mut phase else {
                return;
            };
            let expiry = self.expiry(found.record.work, found.record.created_at);
            if expiry < after(result.expires_at, Duration::from_secs(1)) {
                return;
            }
            result.expires_at = expiry;
            if let Ok(true) | Err(_) = self.replace(&found, phase).await {
                return;
            }
        }
    }

    /// The part of `number` of `result`, of the job `job_id`, verified whole (JOB-3.6).
    pub(in crate::query) async fn part(
        &self,
        job_id: RequestId,
        result: &StoredResult,
        number: u64,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        self.store.read_part(job_id, result.run, number).await
    }
}
