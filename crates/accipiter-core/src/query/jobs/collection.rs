//! Collecting the result of a job (JOB-3): a request of its own, whose question is compiled again
//! with the permissions of the token that collects, and whose data is the stored result.

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::telemetry::RESTRICTED_TARGET;
use accipiter_ports::{
    ActiveModel, FoundJob, Identity, JobPhase, JobPin, StoreError, StoredResult, UtcTimestamp,
};

use super::super::admission::Admission;
use super::super::idempotency::Hold;
use super::super::pinning::Pin;
use super::super::question::{CollectedJob, Question};
use super::super::records::PinnedFacts;
use super::super::refusal::Refusal;
use super::super::stream::ResultStream;
use super::super::{DataComponents, QueryPath, Received, failures};
use super::status::as_of;
use super::{ATTEMPTS, Jobs, after};

/// The `retry_after_seconds` of a result that is not there yet (JOB-3.3a).
const NOT_READY_RETRY_SECONDS: u64 = 1;

/// How long a result is kept for one who reads it, since it last said so.
const READ_FOR: Duration = Duration::from_mins(5);

/// How long before the end of that time it says so again.
const READ_AGAIN: Duration = Duration::from_mins(3);

impl QueryPath {
    /// Delivers to `identity` the result of its job `requested`, with the record and the receipt
    /// of `received` (JOB-3.3), once its permissions are still those that computed it (JOB-3.2),
    /// when `accepts` takes the format its request asked for; and says that format.
    ///
    /// # Errors
    ///
    /// The error of a limit; `ACC_JOB_NOT_FOUND` for a job of another user, for one that does not
    /// exist and without jobs; `ACC_JOB_NOT_READY`; `ACC_API_NOT_ACCEPTABLE`; the error of a job that failed or was
    /// cancelled; `ACC_JOB_EXPIRED`; `ACC_JOB_PERMISSIONS_CHANGED`; the code of a withdrawn
    /// publication (JOB-3.5); or that of a document that cannot be read. Each is recorded.
    pub async fn collect_job(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
        accepts: impl Fn(ResultFormat) -> bool,
    ) -> Result<(ResultFormat, ResultStream), Box<ErrorDocument>> {
        let found = self.collected_job(received, identity, requested, accepts);
        let found = found.await;
        let question = found.map_err(Refusal::from);
        let (collected, question) = match question {
            Ok((collected, question)) => (Some(collected), Ok(question)),
            Err(refusal) => (None, Err(refusal)),
        };
        let format = collected.map_or(ResultFormat::Arrow, |(_, format)| format);
        let admission = async {
            let slot = self.limit(received, identity, true)?;
            Ok(Admission::Runs(slot, question?, Hold::default()))
        };
        match self.run_admitted(received, identity, admission).await {
            Ok(stream) => Ok((format, stream)),
            Err(refused) => {
                let document = self.refuse(received, *refused).await;
                let changed = ErrorCode::JobPermissionsChanged;
                if let (Some((job_id, _)), Some(jobs)) = (collected, &self.jobs)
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
    async fn collected_job(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
        accepts: impl Fn(ResultFormat) -> bool,
    ) -> Result<((RequestId, ResultFormat), Question), Box<ErrorDocument>> {
        let reading = received.request_id;
        let (jobs, found) = self.own_job(identity, requested, reading).await?;
        let job_id = found.record.job_id;
        let result = result_of(&found, reading)?;
        if self
            .components
            .publication
            .is_withdrawn(&found.record.manifest_id)
        {
            let code = ErrorCode::SesPublicationWithdrawn;
            jobs.withdraw_result(job_id, code).await;
            return Err(Box::new(failures::code(code, reading)));
        }
        let failed = |error: StoreError| Box::new(failures::code(error.code(), reading));
        let corrupt = || Box::new(failures::code(ErrorCode::JobResultCorrupt, reading));
        jobs.keep_reading(job_id).await.map_err(failed)?;
        let request = jobs.store.request(job_id).await;
        let request = request.map_err(failed)?.ok_or_else(corrupt)?;
        let format = request.request.result_format.unwrap_or(ResultFormat::Arrow);
        if !accepts(format) {
            let code = ErrorCode::ApiNotAcceptable;
            return Err(Box::new(failures::code(code, reading)));
        }
        let pin = pin_again(&self.components, &request.pin, reading).await?;
        let collected = CollectedJob { job_id, result };
        let question = Question::Stored(
            Arc::new(request.request),
            Arc::new(pin),
            Arc::new(collected),
        );
        Ok(((job_id, format), question))
    }
}

/// The result of `found`, or why there is none (JOB-3.3a, JOB-3.4), answering `reading`.
fn result_of(found: &FoundJob, reading: RequestId) -> Result<StoredResult, Box<ErrorDocument>> {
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
