//! The batches a client did not take in time, in the spool of its request (LIM-7.1): each is
//! written encrypted, read again in its order when there is room for it, and never kept in memory
//! meanwhile.

use std::io::Cursor;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{Spool, Spools, StoreError};
use arrow::array::RecordBatch;
use arrow::ipc::reader::StreamReader;
use arrow::ipc::writer::StreamWriter;

use super::super::sharing::{Failure, PassedBatch};

/// The bytes, before a batch, that hold its own as LIM-6.2 counts them.
const COUNT: usize = size_of::<u64>();

/// The batches of one delivery that wait on disk.
pub(super) struct Overflow {
    /// The spool, absent only while a thread uses it and after one failed.
    spool: Option<Box<dyn Spool>>,
    waiting: u64,
}

impl Overflow {
    /// Opens a spool of `spools`.
    ///
    /// # Errors
    ///
    /// The code of the place that cannot be written (LIM-7.2a).
    pub(super) async fn open(spools: std::sync::Arc<dyn Spools>) -> Result<Self, Failure> {
        let opened = tokio::task::spawn_blocking(move || spools.open()).await;
        let spool = opened.map_err(|_| Failure::Unexpected)?.map_err(of_store)?;
        Ok(Self {
            spool: Some(spool),
            waiting: 0,
        })
    }

    /// Whether some batch waits.
    pub(super) const fn is_waiting(&self) -> bool {
        self.waiting > 0
    }

    /// Writes `batch` after those that wait, and frees the memory that held it.
    ///
    /// # Errors
    ///
    /// The code of the place that cannot be written (LIM-7.2a).
    pub(super) async fn write(&mut self, batch: PassedBatch) -> Result<(), Failure> {
        self.with_spool(move |spool| {
            let part = encoded(&batch.batch, batch.bytes)?;
            drop(batch);
            spool.write(part).map_err(of_store)
        })
        .await?;
        self.waiting = self.waiting.saturating_add(1);
        Ok(())
    }

    /// The first batch that waits, with its bytes as LIM-6.2 counts them.
    ///
    /// # Errors
    ///
    /// The code of the place that cannot be read.
    pub(super) async fn read(&mut self) -> Result<Option<(RecordBatch, u64)>, Failure> {
        if !self.is_waiting() {
            return Ok(None);
        }
        let read = self
            .with_spool(|spool| {
                let part = spool.read().map_err(of_store)?;
                part.map(|part| decoded(&part)).transpose()
            })
            .await?;
        self.waiting = self.waiting.saturating_sub(1);
        read.ok_or(Failure::Unexpected).map(Some)
    }

    /// Deletes the spool (LIM-7.2).
    pub(super) async fn delete(mut self) {
        let spool = self.spool.take();
        let _ = tokio::task::spawn_blocking(move || drop(spool)).await;
    }

    /// Runs `used` over the spool, on a thread that may wait for the disk.
    async fn with_spool<T: Send + 'static>(
        &mut self,
        used: impl FnOnce(&mut dyn Spool) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let mut spool = self.spool.take().ok_or(Failure::Unexpected)?;
        let ran = tokio::task::spawn_blocking(move || {
            let outcome = used(spool.as_mut());
            (spool, outcome)
        });
        let (spool, outcome) = ran.await.map_err(|_| Failure::Unexpected)?;
        self.spool = Some(spool);
        outcome
    }
}

/// The failure of a request whose spool cannot be used: it never goes on by holding the process
/// (LIM-7.2a).
fn of_store(error: StoreError) -> Failure {
    let code: ErrorCode = error.code();
    Failure::code(code)
}

/// `batch`, of `bytes` bytes as LIM-6.2 counts them, as one part of a spool.
fn encoded(batch: &RecordBatch, bytes: u64) -> Result<Vec<u8>, Failure> {
    let part = bytes.to_le_bytes().to_vec();
    let write = || {
        let mut writer = StreamWriter::try_new(part, &batch.schema())?;
        writer.write(batch)?;
        writer.into_inner()
    };
    write().map_err(|_| Failure::Unexpected)
}

/// The batch and the bytes of a part that [`encoded`] wrote.
fn decoded(part: &[u8]) -> Result<(RecordBatch, u64), Failure> {
    let (bytes, batch) = part
        .split_first_chunk::<COUNT>()
        .ok_or(Failure::Unexpected)?;
    let read = || {
        StreamReader::try_new(Cursor::new(batch), None)?
            .next()
            .transpose()
    };
    match read() {
        Ok(Some(batch)) => Ok((batch, u64::from_le_bytes(*bytes))),
        Ok(None) | Err(_) => Err(Failure::Unexpected),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::{Array, Int32Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};

    use super::*;

    #[test]
    fn lim_7_1_a_batch_is_the_same_after_the_spool() {
        let fields = vec![
            Field::new("n", DataType::Int32, false),
            Field::new("text", DataType::Utf8, true),
        ];
        let schema = Arc::new(Schema::new(fields));
        let columns: Vec<Arc<dyn Array>> = vec![
            Arc::new(Int32Array::from(vec![1, 2, 3, 4])),
            Arc::new(StringArray::from(vec![
                Some("a"),
                None,
                Some(""),
                Some("ñ"),
            ])),
        ];
        let whole = RecordBatch::try_new(Arc::clone(&schema), columns).unwrap();
        for batch in [whole.slice(1, 2), RecordBatch::new_empty(schema), whole] {
            let part = encoded(&batch, 77).unwrap();
            let (read, bytes) = decoded(&part).unwrap();
            assert_eq!((read, bytes), (batch, 77));
        }
    }

    #[test]
    fn lim_7_1_a_part_that_holds_no_batch_is_an_unexpected_failure() {
        for part in [&[][..], &[0; 8], &[1; 40]] {
            assert!(matches!(decoded(part), Err(Failure::Unexpected)));
        }
    }
}
