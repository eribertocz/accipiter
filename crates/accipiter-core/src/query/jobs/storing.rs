//! The stored result of a job: an Arrow IPC stream, cut in parts of at most 16 MiB (JOB-1.4a).

use arrow::array::RecordBatch;
use arrow::buffer::Buffer;
use arrow::error::ArrowError;
use arrow::ipc::reader::StreamDecoder;
use arrow::ipc::writer::StreamWriter;

/// The most bytes of a part.
const PART_BYTES: usize = 16 * 1024 * 1024;

/// The parts of a result as its batches come.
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

    /// The next whole part, if there is one.
    pub(super) fn whole_part(&mut self) -> Option<Vec<u8>> {
        let bytes = self.stream.as_mut()?.get_mut();
        (bytes.len() >= PART_BYTES).then(|| {
            let rest = bytes.split_off(PART_BYTES);
            std::mem::replace(bytes, rest)
        })
    }

    /// The bytes after the last whole part, which are the last part.
    pub(super) fn last_part(&mut self) -> Option<Vec<u8>> {
        let bytes = std::mem::take(self.stream.as_mut()?.get_mut());
        (!bytes.is_empty()).then_some(bytes)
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
