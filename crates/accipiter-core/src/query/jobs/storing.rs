//! The stored result of a job, cut in parts of at most 16 MiB (JOB-1.4a): an Arrow IPC stream; for
//! a set of pages several of them, so that a page is read without the ones before it; and for an
//! export its file.

use std::collections::VecDeque;

use accipiter_contracts::SignedReceipt;
use accipiter_ports::{ExportFormat, JobWork, ResultColumn, Segment};
use arrow::array::RecordBatch;
use arrow::buffer::Buffer;
use arrow::error::ArrowError;
use arrow::ipc::reader::StreamDecoder;
use arrow::ipc::writer::StreamWriter;

use super::super::sharing::buffer_bytes;
use super::files::{ArrowFile, ParquetFile};

/// The most bytes of a part.
const PART_BYTES: usize = 16 * 1024 * 1024;

/// About how many bytes a segment of a set of pages has.
const SEGMENT_BYTES: usize = 8 * 1024 * 1024;

/// The parts of a result as its batches come, in the form that its job needs.
pub(super) enum ResultWriter {
    /// Of a query.
    Stream(PartWriter),
    /// Of a set of pages.
    Pages(PageWriter),
    /// Of an export to Parquet.
    Parquet(ParquetFile),
    /// Of an export to an Arrow file.
    Arrow(ArrowFile),
}

impl ResultWriter {
    /// The writer of the result of `work`.
    pub(super) fn new(work: JobWork) -> Self {
        match work {
            JobWork::Query | JobWork::Batch => Self::Stream(PartWriter::new()),
            JobWork::Pages(_) => Self::Pages(PageWriter::default()),
            JobWork::Export(ExportFormat::Parquet) => Self::Parquet(ParquetFile::default()),
            JobWork::Export(ExportFormat::Arrow) => Self::Arrow(ArrowFile::default()),
        }
    }

    /// Adds `batch`.
    pub(super) fn add(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        match self {
            Self::Stream(stream) => stream.add(batch),
            Self::Pages(pages) => pages.add(batch),
            Self::Parquet(file) => file.add(batch),
            Self::Arrow(file) => file.add(batch),
        }
    }

    /// Ends the rows of the result, whose columns are `columns`: a file has them even when no
    /// batch came.
    pub(super) fn end_rows(&mut self, columns: &[ResultColumn]) -> Result<(), ArrowError> {
        match self {
            Self::Stream(stream) => stream.finish(),
            Self::Pages(pages) => pages.end_segment(),
            Self::Parquet(file) => file.end_rows(columns),
            Self::Arrow(file) => file.end_rows(columns),
        }
    }

    /// Ends the file of an export with `receipt` inside (RCP-7.3). Any other result is complete.
    pub(super) fn seal(&mut self, receipt: &SignedReceipt) -> Result<(), ArrowError> {
        match self {
            Self::Stream(_) | Self::Pages(_) => Ok(()),
            Self::Parquet(file) => file.seal(receipt),
            Self::Arrow(file) => file.seal(receipt),
        }
    }

    /// The next whole part, if there is one.
    pub(super) fn whole_part(&mut self) -> Option<Vec<u8>> {
        match self {
            Self::Stream(stream) => whole_part(stream.bytes()?),
            Self::Pages(pages) => pages.next_part(),
            Self::Parquet(file) => whole_part(file.bytes()?),
            Self::Arrow(file) => whole_part(file.bytes()?),
        }
    }

    /// The bytes after the last whole part, if there are some.
    pub(super) fn rest(&mut self) -> Option<Vec<u8>> {
        let bytes = match self {
            Self::Stream(stream) => stream.bytes()?,
            Self::Pages(pages) => return pages.next_part(),
            Self::Parquet(file) => file.bytes()?,
            Self::Arrow(file) => file.bytes()?,
        };
        let bytes = std::mem::take(bytes);
        (!bytes.is_empty()).then_some(bytes)
    }

    /// The segments of a set of pages; none for any other result.
    pub(super) fn segments(self) -> Vec<Segment> {
        match self {
            Self::Pages(pages) => pages.segments,
            Self::Stream(_) | Self::Parquet(_) | Self::Arrow(_) => Vec::new(),
        }
    }
}

/// The first bytes of `bytes`, as many as a whole part has, if there are so many.
fn whole_part(bytes: &mut Vec<u8>) -> Option<Vec<u8>> {
    (bytes.len() >= PART_BYTES).then(|| {
        let rest = bytes.split_off(PART_BYTES);
        std::mem::replace(bytes, rest)
    })
}

/// The segments of a set of pages as its batches come.
#[derive(Default)]
pub(super) struct PageWriter {
    /// The segment that is being written, if there is one, and its rows.
    open: Option<(StreamWriter<Vec<u8>>, u64)>,
    /// The parts of the segments before it that are not stored yet.
    parts: VecDeque<Vec<u8>>,
    segments: Vec<Segment>,
}

impl PageWriter {
    /// Adds `batch`, a large one in several segments.
    fn add(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        let segments = usize::try_from(buffer_bytes(batch)).unwrap_or(usize::MAX) / SEGMENT_BYTES;
        let rows = batch.num_rows().div_ceil(segments.max(1)).max(1);
        let mut first = 0;
        while first < batch.num_rows() {
            let taken = rows.min(batch.num_rows() - first);
            self.add_to_segment(&batch.slice(first, taken))?;
            first += taken;
        }
        Ok(())
    }

    fn add_to_segment(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        let (mut stream, rows) = match self.open.take() {
            Some(open) => open,
            None => (StreamWriter::try_new(Vec::new(), &batch.schema())?, 0),
        };
        stream.write(batch)?;
        let is_full = stream.get_ref().len() >= SEGMENT_BYTES;
        let added = u64::try_from(batch.num_rows()).unwrap_or(u64::MAX);
        self.open = Some((stream, rows.saturating_add(added)));
        if is_full { self.end_segment() } else { Ok(()) }
    }

    /// Ends the segment that is being written.
    fn end_segment(&mut self) -> Result<(), ArrowError> {
        let Some((mut stream, rows)) = self.open.take() else {
            return Ok(());
        };
        stream.finish()?;
        let mut bytes = stream.into_inner()?;
        let before = self.parts.len();
        while let Some(part) = whole_part(&mut bytes) {
            self.parts.push_back(part);
        }
        if !bytes.is_empty() {
            self.parts.push_back(bytes);
        }
        let parts = u64::try_from(self.parts.len() - before).unwrap_or(u64::MAX);
        self.segments.push(Segment { parts, rows });
        Ok(())
    }

    fn next_part(&mut self) -> Option<Vec<u8>> {
        self.parts.pop_front()
    }
}

/// The parts of an Arrow IPC stream as its batches come.
pub(super) struct PartWriter {
    /// Absent until the columns of the result are known by its first batch.
    stream: Option<StreamWriter<Vec<u8>>>,
}

impl PartWriter {
    pub(super) const fn new() -> Self {
        Self { stream: None }
    }

    /// Adds `batch`.
    pub(super) fn add(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        let stream = match self.stream.take() {
            Some(stream) => stream,
            None => StreamWriter::try_new(Vec::new(), &batch.schema())?,
        };
        self.stream.insert(stream).write(batch)
    }

    /// Ends the stream. A result without a batch has none, and no part.
    pub(super) fn finish(&mut self) -> Result<(), ArrowError> {
        self.stream.as_mut().map_or(Ok(()), StreamWriter::finish)
    }

    /// The bytes that are not in a part yet.
    fn bytes(&mut self) -> Option<&mut Vec<u8>> {
        self.stream.as_mut().map(StreamWriter::get_mut)
    }
}

/// The batches of a stored result, read part by part.
pub(in crate::query) struct StoredParts {
    decoder: StreamDecoder,
    part: Buffer,
}

impl StoredParts {
    pub(in crate::query) fn new() -> Self {
        Self {
            decoder: StreamDecoder::new(),
            part: Buffer::from(Vec::<u8>::new()),
        }
    }

    /// Reads `part`, the one after the last: [`Self::next`] gives its batches.
    pub(in crate::query) fn read(&mut self, part: Vec<u8>) {
        self.part = Buffer::from(part);
    }

    /// The next batch that ends in the part, or `None` when it has no more.
    pub(in crate::query) fn next(&mut self) -> Result<Option<RecordBatch>, ArrowError> {
        self.decoder.decode(&mut self.part)
    }

    /// Checks that the stream ended with the last part.
    pub(in crate::query) fn finish(&mut self) -> Result<(), ArrowError> {
        self.decoder.finish()
    }
}

#[cfg(test)]
mod tests;
