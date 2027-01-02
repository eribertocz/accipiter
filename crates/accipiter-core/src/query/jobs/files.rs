//! The file of an export, written as the batches of its result come (JOB-5.2a): its receipt goes in
//! its last bytes, because it exists only after the last row (RCP-7.3).

use std::sync::Arc;

use accipiter_contracts::SignedReceipt;
use accipiter_ports::{EXPORTED_RECEIPT, ResultColumn};
use arrow::array::RecordBatch;
use arrow::compute::{CastOptions, cast_with_options};
use arrow::datatypes::{DataType, Schema, SchemaRef, TimeUnit};
use arrow::error::ArrowError;
use arrow::ipc::writer::FileWriter;
use parquet::arrow::arrow_writer::ArrowWriterOptions;
use parquet::arrow::{ArrowWriter, add_encoded_arrow_schema_to_metadata};
use parquet::basic::Compression;
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;

use super::super::columns::arrow_schema;

/// The bytes of a group of rows, the most that stays in memory until it is written.
const ROW_GROUP_BYTES: usize = 32 * 1024 * 1024;

/// A Parquet file, compressed with Snappy.
#[derive(Default)]
pub(super) struct ParquetFile {
    /// The writer and the schema of the file, which is that of the result but for the timestamps in
    /// seconds. Absent until the columns are known, by the first batch or the end.
    file: Option<(ArrowWriter<Vec<u8>>, SchemaRef)>,
}

impl ParquetFile {
    pub(super) fn add(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        let (file, schema) = self.open(&batch.schema())?;
        file.write(&in_schema(batch, schema)?)?;
        if file.in_progress_size() >= ROW_GROUP_BYTES {
            file.flush()?;
        }
        file.sync().map_err(ArrowError::from)
    }

    pub(super) fn end_rows(&mut self, columns: &[ResultColumn]) -> Result<(), ArrowError> {
        let (file, _) = self.open(&schema_of(columns)?)?;
        file.flush()?;
        file.sync().map_err(ArrowError::from)
    }

    pub(super) fn seal(&mut self, receipt: &SignedReceipt) -> Result<(), ArrowError> {
        let (file, _) = self.file.as_mut().ok_or_else(unopened)?;
        let receipt = receipt.as_str().to_owned();
        file.append_key_value_metadata(KeyValue::new(EXPORTED_RECEIPT.to_owned(), receipt));
        file.finish()?;
        Ok(())
    }

    /// The bytes that are not in a part yet.
    pub(super) fn bytes(&mut self) -> Option<&mut Vec<u8>> {
        self.file.as_mut().map(|(file, _)| file.inner_mut())
    }

    fn open(
        &mut self,
        schema: &Schema,
    ) -> Result<&mut (ArrowWriter<Vec<u8>>, SchemaRef), ArrowError> {
        let file = match self.file.take() {
            Some(file) => file,
            None => Self::begin(schema)?,
        };
        Ok(self.file.insert(file))
    }

    /// A new file for a result of `schema`.
    fn begin(schema: &Schema) -> Result<(ArrowWriter<Vec<u8>>, SchemaRef), ArrowError> {
        let mut properties = WriterProperties::builder()
            .set_compression(Compression::SNAPPY)
            .build();
        // The schema of the result, not that of the file: it says which timestamps are in seconds.
        add_encoded_arrow_schema_to_metadata(schema, &mut properties);
        let options = ArrowWriterOptions::new()
            .with_properties(properties)
            .with_skip_arrow_metadata(true);
        let schema = Arc::new(parquet_schema(schema));
        let file = ArrowWriter::try_new_with_options(Vec::new(), Arc::clone(&schema), options)?;
        Ok((file, schema))
    }
}

/// An Arrow IPC file, not compressed.
#[derive(Default)]
pub(super) struct ArrowFile(Option<FileWriter<Vec<u8>>>);

impl ArrowFile {
    pub(super) fn add(&mut self, batch: &RecordBatch) -> Result<(), ArrowError> {
        self.open(&batch.schema())?.write(batch)
    }

    pub(super) fn end_rows(&mut self, columns: &[ResultColumn]) -> Result<(), ArrowError> {
        if self.0.is_none() {
            self.open(&schema_of(columns)?)?;
        }
        Ok(())
    }

    pub(super) fn seal(&mut self, receipt: &SignedReceipt) -> Result<(), ArrowError> {
        let file = self.0.as_mut().ok_or_else(unopened)?;
        file.write_metadata(EXPORTED_RECEIPT, receipt.as_str());
        file.finish()
    }

    /// The bytes that are not in a part yet.
    pub(super) fn bytes(&mut self) -> Option<&mut Vec<u8>> {
        self.0.as_mut().map(FileWriter::get_mut)
    }

    fn open(&mut self, schema: &Schema) -> Result<&mut FileWriter<Vec<u8>>, ArrowError> {
        let file = match self.0.take() {
            Some(file) => file,
            None => FileWriter::try_new(Vec::new(), schema)?,
        };
        Ok(self.0.insert(file))
    }
}

fn unopened() -> ArrowError {
    ArrowError::IpcError("the file was not begun".to_owned())
}

fn schema_of(columns: &[ResultColumn]) -> Result<Schema, ArrowError> {
    arrow_schema(columns)
        .ok_or_else(|| ArrowError::SchemaError("a column has no Arrow type".to_owned()))
}

/// The schema in which Parquet keeps a result of `schema`. Parquet has no timestamp in seconds: one
/// is written in milliseconds (JOB-5.2b).
fn parquet_schema(schema: &Schema) -> Schema {
    let fields = schema.fields().iter();
    let fields = fields.map(|field| {
        let stored = parquet_type(field.data_type());
        field.as_ref().clone().with_data_type(stored)
    });
    Schema::new(fields.collect::<Vec<_>>())
}

fn parquet_type(data_type: &DataType) -> DataType {
    match data_type {
        DataType::Timestamp(TimeUnit::Second, zone) => {
            DataType::Timestamp(TimeUnit::Millisecond, zone.clone())
        }
        DataType::List(element) => {
            let stored = parquet_type(element.data_type());
            let element = element.as_ref().clone().with_data_type(stored);
            DataType::List(Arc::new(element))
        }
        data_type => data_type.clone(),
    }
}

/// `batch` with the types of `schema`.
fn in_schema(batch: &RecordBatch, schema: &SchemaRef) -> Result<RecordBatch, ArrowError> {
    let options = CastOptions {
        safe: false,
        ..CastOptions::default()
    };
    let columns = batch.columns().iter().zip(schema.fields());
    let columns = columns.map(|(column, field)| {
        if column.data_type() == field.data_type() {
            Ok(Arc::clone(column))
        } else {
            cast_with_options(column, field.data_type(), &options)
        }
    });
    RecordBatch::try_new(Arc::clone(schema), columns.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests;
