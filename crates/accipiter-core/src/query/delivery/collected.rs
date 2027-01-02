//! The stored result of a job on its way to who collects it (JOB-3.3, JOB-3.6): whole, the rows of
//! one page (JOB-6.1) or the bytes of a file (JOB-5.4). Each part is verified whole before
//! anything of it is sent.

use std::ops::Range;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{MonotonicInstant, ResultFacts, ResultFingerprinter, StoredResult};
use arrow::array::RecordBatch;

use super::super::jobs::{Jobs, PageRows, StoredParts};
use super::super::question::{CollectedJob, Taken};
use super::super::sharing::{Failure, PassedBatch, buffer_bytes};
use super::obtaining::{Obtained, Obtaining, Stopped};

/// How often a reader that is not finished looks whether it has to say that it still reads.
const KEEP: Duration = Duration::from_secs(30);

/// The reading of one stored result.
struct Reading<'a> {
    jobs: &'a Jobs,
    collected: &'a CollectedJob,
    /// When it last said that it reads.
    kept: MonotonicInstant,
}

fn corrupt() -> Stopped {
    Failure::code(ErrorCode::JobResultCorrupt).into()
}

impl Reading<'_> {
    /// Says again that the result is being read, if it is time to.
    async fn keep(&mut self) {
        let now = self.jobs.clock.now_monotonic();
        if now.duration_since(self.kept) >= KEEP {
            // A store that does not take it now is asked again with the next batch.
            let _ = self.jobs.keep_reading(self.collected.job_id).await;
            self.kept = now;
        }
    }
}

impl Obtaining<'_, '_> {
    /// Passes what `collected` takes of its result; the rows of a page through `fingerprinter`. A
    /// result that does not verify is removed.
    ///
    /// # Errors
    ///
    /// `ACC_JOB_RESULT_CORRUPT` (JOB-3.6), the code of the store, or the withdrawal of the
    /// request.
    pub(super) async fn collected(
        &mut self,
        collected: &CollectedJob,
        fingerprinter: Box<dyn ResultFingerprinter>,
    ) -> Result<Obtained, Stopped> {
        let Some(jobs) = self.run.jobs else {
            return Err(Failure::Unexpected.into());
        };
        self.progress.running().await;
        let mut reading = Reading {
            jobs,
            collected,
            kept: jobs.clock.now_monotonic(),
        };
        let passed = match collected.taken {
            Taken::Rows => self.pass_rows(&mut reading).await,
            Taken::File => self.pass_file(&mut reading).await,
            Taken::Page { first, rows } => {
                self.pass_page(&mut reading, (first, rows), fingerprinter)
                    .await
            }
        };
        if let Err(Stopped::Failed(failure)) = &passed
            && failure.is(ErrorCode::JobResultCorrupt)
        {
            let code = ErrorCode::JobResultCorrupt;
            jobs.withdraw_result(collected.job_id, code).await;
        }
        passed?;
        self.passage.all_taken().await?;
        if let Taken::Page { .. } = collected.taken {
            jobs.page_delivered(collected.job_id).await;
        }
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

    /// The part of `number`, verified.
    async fn part(&self, reading: &Reading<'_>, number: u64) -> Result<Vec<u8>, Stopped> {
        let CollectedJob { job_id, result, .. } = reading.collected;
        let read = tokio::select! {
            biased;
            () = self.run.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
            read = reading.jobs.part(*job_id, result, number) => read,
        };
        let read = read.map_err(|error| Stopped::from(Failure::code(error.code())))?;
        read.ok_or_else(corrupt)
    }

    /// Passes every row of a result.
    async fn pass_rows(&mut self, reading: &mut Reading<'_>) -> Result<(), Stopped> {
        let result = &reading.collected.result;
        self.pass_stream(reading, 0..result.parts, &mut |batch| Ok(Some(batch)))
            .await?;
        self.sent_as_stored(result.rows)
    }

    /// Passes the `rows` rows after the first `first` of a set of pages, from the segments that
    /// hold them.
    async fn pass_page(
        &mut self,
        reading: &mut Reading<'_>,
        (first, rows): (u64, u64),
        fingerprinter: Box<dyn ResultFingerprinter>,
    ) -> Result<(), Stopped> {
        let (segments, before) = segments_of(&reading.collected.result, first, rows);
        let mut page = PageRows::new(first.saturating_sub(before), rows, fingerprinter);
        for parts in segments {
            self.pass_stream(reading, parts, &mut |batch| {
                page.of(&batch).map_err(|_| corrupt())
            })
            .await?;
        }
        let _ = reading.collected.page_fingerprint.set(page.finish());
        self.sent_as_stored(rows)
    }

    /// Passes what `chosen` gives of each batch of the Arrow IPC stream in `numbers`.
    async fn pass_stream(
        &mut self,
        reading: &mut Reading<'_>,
        numbers: Range<u64>,
        chosen: &mut (dyn FnMut(RecordBatch) -> Result<Option<RecordBatch>, Stopped> + Send),
    ) -> Result<(), Stopped> {
        if numbers.is_empty() {
            return Ok(());
        }
        let mut parts = StoredParts::new();
        for number in numbers {
            parts.read(self.part(reading, number).await?);
            while let Some(batch) = parts.next().map_err(|_| corrupt())? {
                if let Some(batch) = chosen(batch)? {
                    let bytes = buffer_bytes(&batch);
                    self.send(PassedBatch::read(batch, bytes)).await?;
                }
                reading.keep().await;
            }
        }
        parts.finish().map_err(|_| corrupt())
    }

    /// Passes the bytes of a file.
    async fn pass_file(&mut self, reading: &mut Reading<'_>) -> Result<(), Stopped> {
        let result = &reading.collected.result;
        for number in 0..result.parts {
            let part = self.part(reading, number).await?;
            self.passage.send_bytes(part).await?;
            self.delivered().await;
            reading.keep().await;
        }
        if self.passage.sent_bytes() != result.stored_bytes {
            return Err(corrupt());
        }
        Ok(())
    }

    fn sent_as_stored(&self, rows: u64) -> Result<(), Stopped> {
        (self.passage.sent_rows() == rows)
            .then_some(())
            .ok_or_else(corrupt)
    }
}

/// The parts of each segment of `result` that holds some of the `rows` rows after the first
/// `first`, and the rows before those segments.
fn segments_of(result: &StoredResult, first: u64, rows: u64) -> (Vec<Range<u64>>, u64) {
    let (mut chosen, mut before) = (Vec::new(), 0);
    let (mut part, mut row) = (0_u64, 0_u64);
    for segment in &result.segments {
        let (parts, end) = (
            part.saturating_add(segment.parts),
            row.saturating_add(segment.rows),
        );
        if end > first && row < first.saturating_add(rows) {
            if chosen.is_empty() {
                before = row;
            }
            chosen.push(part..parts);
        }
        (part, row) = (parts, end);
    }
    (chosen, before)
}
