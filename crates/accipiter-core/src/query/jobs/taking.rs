//! What a run takes of its result: every batch goes to the work place as it comes (JOB-1.4a), and
//! the first page of a set also to the client that waits for it (JOB-6.2).

use std::num::NonZeroU64;

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    FingerprintFailure, JobWork, ResultColumn, ResultFingerprinter, Segment, StoreError,
};
use arrow::array::RecordBatch;
use arrow::error::ArrowError;

use super::super::delivery::JSON_MAXIMUM_ROWS;
use super::super::outlet::{Completed, Next};
use super::super::question::Keeping;
use super::super::stream::{ResultItem, ResultStream};
use super::running::Running;
use super::storing::ResultWriter;

/// The first page of a set, for the client that created it (JOB-6.2a).
pub struct FirstPage {
    /// The columns of the result.
    pub columns: Vec<ResultColumn>,
    /// The rows of the page.
    pub batches: Vec<RecordBatch>,
    /// The receipt of the result and of the page (RCP-3.7).
    pub receipt: SignedReceipt,
}

/// What a run stored.
pub(super) struct Stored {
    pub(super) completed: Completed,
    pub(super) receipt: SignedReceipt,
    pub(super) parts: u64,
    pub(super) bytes: u64,
    pub(super) segments: Vec<Segment>,
    pub(super) first_page: Option<FirstPage>,
}

/// The parts stored so far.
#[derive(Default)]
struct Parts {
    count: u64,
    bytes: u64,
    /// Whether one could not be stored: the rest of the result is dropped.
    failed: bool,
}

/// The rows of a page as the result comes.
pub(in crate::query) struct PageRows {
    /// The rows before the page that did not come yet.
    before: u64,
    /// The rows of the page that did not come yet.
    left: u64,
    fingerprinter: Box<dyn ResultFingerprinter>,
}

impl PageRows {
    /// The page of `rows` rows after the first `before`, fingerprinted with `fingerprinter`.
    pub(in crate::query) fn new(
        before: u64,
        rows: u64,
        fingerprinter: Box<dyn ResultFingerprinter>,
    ) -> Self {
        Self {
            before,
            left: rows,
            fingerprinter,
        }
    }

    /// The rows of `batch`, the next one of the result, that are of the page.
    pub(in crate::query) fn of(
        &mut self,
        batch: &RecordBatch,
    ) -> Result<Option<RecordBatch>, FingerprintFailure> {
        let rows = batch.num_rows();
        let skipped = usize::try_from(self.before).map_or(rows, |before| before.min(rows));
        let taken = usize::try_from(self.left).unwrap_or(usize::MAX);
        let taken = taken.min(rows - skipped);
        self.before = self.before.saturating_sub(count(skipped));
        if taken == 0 {
            return Ok(None);
        }
        self.left = self.left.saturating_sub(count(taken));
        let page = batch.slice(skipped, taken);
        self.fingerprinter.add(&page)?;
        Ok(Some(page))
    }

    /// The fingerprint of the rows of the page.
    pub(in crate::query) fn finish(self) -> String {
        self.fingerprinter.finish()
    }
}

fn count(rows: usize) -> u64 {
    u64::try_from(rows).unwrap_or(u64::MAX)
}

/// The taking of one result.
struct Taking<'a> {
    run: &'a Running,
    keeping: &'a Keeping,
    writer: ResultWriter,
    parts: Parts,
    rows: u64,
    /// The rows of a page of a set in the `json` format, whose maximum is for each page.
    json_page: Option<NonZeroU64>,
    /// The first page, when its client waits for it, and its rows so far.
    page: Option<PageRows>,
    page_batches: Vec<RecordBatch>,
}

impl Running {
    /// Takes every item of `stream`, the result of a request in `format` whose result is stored as
    /// `keeping` says: each part is stored as it fills, and the last one before the delivery knows
    /// that its batches were taken, so that no receipt exists without its result. A file ends
    /// after it, with its receipt (RCP-7.3).
    pub(super) async fn take_all(
        &self,
        stream: &mut ResultStream,
        keeping: &Keeping,
        format: ResultFormat,
    ) -> Result<Stored, Box<ErrorDocument>> {
        let json_page = match (keeping.work, format) {
            (JobWork::Pages(rows), ResultFormat::Json) => Some(rows),
            _ => None,
        };
        let page = json_page.filter(|_| self.answers());
        let page = page.map(|rows| {
            let fingerprinter = self.fingerprinter(&stream.columns())?;
            Ok::<_, Box<ErrorDocument>>(PageRows::new(0, rows.get(), fingerprinter))
        });
        let mut taking = Taking {
            run: self,
            keeping,
            writer: ResultWriter::new(keeping.work),
            parts: Parts::default(),
            rows: 0,
            json_page,
            page: page.transpose()?,
            page_batches: Vec::new(),
        };
        loop {
            let item = match stream.next_or_all_given().await {
                Next::Item(item) => item,
                Next::AllGiven => {
                    taking.end_rows(stream).await;
                    // Nothing follows but the receipt or an error.
                    stream.next_ahead().await
                }
            };
            match item {
                Some(ResultItem::Batch(batch)) => taking.batch(&batch, stream).await,
                Some(ResultItem::Receipt(receipt)) => return taking.end(receipt, stream).await,
                Some(ResultItem::Error(document)) => return Err(Box::new(document)),
                Some(ResultItem::Moved(_) | ResultItem::Bytes(_)) | None => {
                    return Err(self.failed(ErrorCode::Internal));
                }
            }
        }
    }
}

impl Taking<'_> {
    /// Takes `batch`. When it cannot be kept, the execution is cancelled and ends with the code of
    /// why.
    async fn batch(&mut self, batch: &RecordBatch, stream: &ResultStream) {
        if self.parts.failed {
            return;
        }
        let rows = count(batch.num_rows());
        self.run.claim.count_rows(rows);
        self.rows = self.rows.saturating_add(rows);
        let taken = match self.checked(batch) {
            Ok(()) => self.written(Self::add, batch).await,
            Err(code) => Err(code),
        };
        self.settle(taken, stream);
    }

    fn add(writer: &mut ResultWriter, batch: &RecordBatch) -> Result<(), ArrowError> {
        writer.add(batch)
    }

    /// Checks the rows of a page in `json`, and keeps those of `batch` that are of the first page.
    fn checked(&mut self, batch: &RecordBatch) -> Result<(), ErrorCode> {
        let of_a_page = self.json_page.map_or(0, |rows| rows.get().min(self.rows));
        if of_a_page > JSON_MAXIMUM_ROWS {
            return Err(ErrorCode::RecResultFormatTooLarge);
        }
        if let Some(page) = &mut self.page {
            let of_page = page.of(batch).map_err(|_| ErrorCode::Internal)?;
            self.page_batches.extend(of_page);
        }
        Ok(())
    }

    /// Writes `what` with `write`, and stores the parts that it fills.
    async fn written<W: ?Sized>(
        &mut self,
        write: impl FnOnce(&mut ResultWriter, &W) -> Result<(), ArrowError>,
        what: &W,
    ) -> Result<(), ErrorCode> {
        write(&mut self.writer, what).map_err(|_| ErrorCode::Internal)?;
        while let Some(part) = self.writer.whole_part() {
            self.put(part).await?;
        }
        Ok(())
    }

    /// Stores what is left of the rows, and only then lets the receipt come.
    async fn end_rows(&mut self, stream: &ResultStream) {
        if self.parts.failed {
            return;
        }
        let columns = stream.columns();
        let ended = async {
            self.written(ResultWriter::end_rows, columns.as_slice())
                .await?;
            self.put_rest().await
        };
        let ended = ended.await;
        self.settle(ended, stream);
        if self.parts.failed {
            return;
        }
        if let Some(page) = self.page.take() {
            let _ = self.keeping.first_page.set(page.finish());
        }
        stream.all_taken();
    }

    /// Ends the result with its `receipt`.
    async fn end(
        mut self,
        receipt: SignedReceipt,
        stream: &ResultStream,
    ) -> Result<Stored, Box<ErrorDocument>> {
        let sealed = async {
            self.written(ResultWriter::seal, &receipt).await?;
            self.put_rest().await
        };
        sealed.await.map_err(|code| self.run.failed(code))?;
        let completed = stream.completed();
        let completed = completed.ok_or_else(|| self.run.failed(ErrorCode::Internal))?;
        let first_page = self.keeping.first_page.get().map(|_| FirstPage {
            columns: stream.columns(),
            batches: std::mem::take(&mut self.page_batches),
            receipt: receipt.clone(),
        });
        Ok(Stored {
            completed,
            receipt,
            parts: self.parts.count,
            bytes: self.parts.bytes,
            segments: self.writer.segments(),
            first_page,
        })
    }

    fn settle(&mut self, taken: Result<(), ErrorCode>, stream: &ResultStream) {
        if let Err(code) = taken {
            self.parts.failed = true;
            stream.stopper().fail(code);
        }
    }

    async fn put_rest(&mut self) -> Result<(), ErrorCode> {
        while let Some(part) = self.writer.rest() {
            self.put(part).await?;
        }
        Ok(())
    }

    /// Stores `part`, once the quotas admit it.
    async fn put(&mut self, part: Vec<u8>) -> Result<(), ErrorCode> {
        let bytes = u64::try_from(part.len()).unwrap_or(u64::MAX);
        let claim = &self.run.claim;
        claim.reserve(bytes).await?;
        let store = &self.run.jobs.store;
        let written = store.write_part(self.run.job_id, claim.run(), self.parts.count, part);
        written.await.map_err(|error| match error {
            StoreError::Full => ErrorCode::JobStorageFull,
            StoreError::Unavailable => error.code(),
        })?;
        self.parts.count += 1;
        self.parts.bytes = self.parts.bytes.saturating_add(bytes);
        Ok(())
    }
}
