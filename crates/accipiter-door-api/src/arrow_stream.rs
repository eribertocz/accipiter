//! The Arrow IPC stream of a result: its schema, its batches as they pass and the end-of-stream
//! marker, written only once the result is complete (API-3.3, API-3.7, API-3.8).
//!
//! The schema is that of the first batch. A result without any batch takes the schema of its
//! columns, each logical type with the one Arrow type the executors deliver for it (Menura
//! EXE-3.1); a timestamp with time zone takes the zone `UTC`.

use accipiter_core::arrow_schema;
use accipiter_core::interfaces::ResultColumn;
use arrow::array::RecordBatch;
use arrow::ipc::writer::StreamWriter;

/// The stream could not be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncodeError;

/// The writer of one Arrow IPC stream, which hands over its bytes as they are written.
pub(crate) struct ArrowEncoder {
    writer: Option<StreamWriter<Vec<u8>>>,
}

impl ArrowEncoder {
    /// The writer of a result, which writes no byte before its first batch or its end.
    pub(crate) const fn new() -> Self {
        Self { writer: None }
    }

    /// The bytes of `batch`, preceded by the schema when it is the first.
    pub(crate) fn batch(&mut self, batch: &RecordBatch) -> Result<Vec<u8>, EncodeError> {
        if self.writer.is_none() {
            self.writer =
                Some(StreamWriter::try_new(Vec::new(), &batch.schema()).map_err(|_| EncodeError)?);
        }
        let writer = self.writer.as_mut().ok_or(EncodeError)?;
        writer.write(batch).map_err(|_| EncodeError)?;
        Ok(std::mem::take(writer.get_mut()))
    }

    /// The last bytes of a complete result: the schema of `columns`, the columns of the result
    /// as they are when it ends, if no batch came, then the end-of-stream marker.
    pub(crate) fn finish(&mut self, columns: &[ResultColumn]) -> Result<Vec<u8>, EncodeError> {
        if self.writer.is_none() {
            let schema = arrow_schema(columns).ok_or(EncodeError)?;
            self.writer =
                Some(StreamWriter::try_new(Vec::new(), &schema).map_err(|_| EncodeError)?);
        }
        let writer = self.writer.as_mut().ok_or(EncodeError)?;
        writer.finish().map_err(|_| EncodeError)?;
        Ok(std::mem::take(writer.get_mut()))
    }
}
