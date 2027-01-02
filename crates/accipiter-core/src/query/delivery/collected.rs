//! The stored result of a job on its way to who collects it (JOB-3.3, JOB-3.6): each part is
//! verified whole before a batch of it is sent.

use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::ResultFacts;

use super::super::jobs::{Jobs, StoredParts};
use super::super::question::CollectedJob;
use super::super::sharing::{Failure, PassedBatch, buffer_bytes};
use super::obtaining::{Obtained, Obtaining, Stopped};

/// How often a reader that is not finished looks whether it has to say that it still reads.
const KEEP: Duration = Duration::from_secs(30);

impl Obtaining<'_, '_> {
    /// Passes the result of `collected`. One that does not verify is removed.
    ///
    /// # Errors
    ///
    /// `ACC_JOB_RESULT_CORRUPT` (JOB-3.6), the code of the store, or the withdrawal of the
    /// request.
    pub(super) async fn collected(
        &mut self,
        collected: &CollectedJob,
    ) -> Result<Obtained, Stopped> {
        let Some(jobs) = self.run.jobs else {
            return Err(Failure::Unexpected.into());
        };
        self.progress.running().await;
        let passed = self.pass_parts(jobs, collected).await;
        if let Err(Stopped::Failed(failure)) = &passed
            && failure.is(ErrorCode::JobResultCorrupt)
        {
            let code = ErrorCode::JobResultCorrupt;
            jobs.withdraw_result(collected.job_id, code).await;
        }
        passed?;
        let result = &collected.result;
        Ok(Obtained {
            facts: ResultFacts {
                rows: result.rows,
                bytes: result.bytes,
                fingerprint: result.fingerprint.clone(),
                computed_at: result.computed_at,
                plan_hash: result.plan_hash.clone(),
            },
            cache: false,
            shared: false,
        })
    }

    async fn pass_parts(&mut self, jobs: &Jobs, collected: &CollectedJob) -> Result<(), Stopped> {
        let corrupt = || Stopped::from(Failure::code(ErrorCode::JobResultCorrupt));
        let (job_id, result) = (collected.job_id, &collected.result);
        let mut parts = StoredParts::new();
        let mut kept = jobs.clock.now_monotonic();
        for number in 0..result.parts {
            let read = tokio::select! {
                biased;
                () = self.run.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
                read = jobs.part(job_id, result, number) => read,
            };
            let read = read.map_err(|error| Stopped::from(Failure::code(error.code())))?;
            parts.read(read.ok_or_else(corrupt)?);
            while let Some(batch) = parts.next().map_err(|_| corrupt())? {
                let bytes = buffer_bytes(&batch);
                self.send(PassedBatch::read(batch, bytes)).await?;
                let now = jobs.clock.now_monotonic();
                if now.duration_since(kept) >= KEEP {
                    // A store that does not take it now is asked again with the next batch.
                    let _ = jobs.keep_reading(job_id).await;
                    kept = now;
                }
            }
        }
        if result.parts > 0 {
            parts.finish().map_err(|_| corrupt())?;
        }
        if self.passage.sent_rows() != result.rows {
            return Err(corrupt());
        }
        self.passage.all_taken().await
    }
}
