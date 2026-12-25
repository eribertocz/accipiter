//! The portions of a batch that is too large to travel whole: what waits between a worker process
//! and a client is counted in batches, so that each one must be small for the main process to
//! hold little of a result (LIM-7.1).

use arrow::array::{Array, RecordBatch};

/// The most bytes of a portion, except one of a single row.
const PORTION_BYTES: usize = 512 * 1024;

/// Hands `batch` to `deliver`, whole or halved until each portion is small, in the order of its
/// rows.
///
/// # Errors
///
/// That of `deliver`, which stops the delivery.
pub fn in_portions<E>(
    batch: &RecordBatch,
    deliver: &mut impl FnMut(&RecordBatch) -> Result<(), E>,
) -> Result<(), E> {
    let rows = batch.num_rows();
    if rows < 2 || bytes(batch) <= PORTION_BYTES {
        return deliver(batch);
    }
    let half = rows / 2;
    in_portions(&batch.slice(0, half), deliver)?;
    in_portions(&batch.slice(half, rows - half), deliver)
}

/// The bytes of the rows of `batch`, without those of the batch it was cut from. A column whose
/// bytes are not known counts none.
fn bytes(batch: &RecordBatch) -> usize {
    let columns = batch.columns().iter();
    columns
        .map(|column| column.to_data().get_slice_memory_size().unwrap_or(0))
        .fold(0, usize::saturating_add)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow::array::StringArray;
    use arrow::compute::concat_batches;
    use arrow::datatypes::{DataType, Field, Schema};

    use super::*;

    fn batch(texts: &[usize]) -> RecordBatch {
        let texts = texts.iter().map(|&letters| "a".repeat(letters));
        let schema = Schema::new(vec![Field::new("text", DataType::Utf8, false)]);
        let texts = StringArray::from_iter_values(texts);
        RecordBatch::try_new(Arc::new(schema), vec![Arc::new(texts)]).unwrap()
    }

    fn portions(batch: &RecordBatch) -> Vec<RecordBatch> {
        let mut portions = Vec::new();
        let delivered = in_portions(batch, &mut |portion: &RecordBatch| {
            portions.push(portion.clone());
            Ok::<(), ()>(())
        });
        assert_eq!(delivered, Ok(()));
        portions
    }

    #[test]
    fn lim_7_1_a_large_batch_travels_in_small_portions_with_the_same_rows() {
        let whole = batch(&[4096; 2048]);
        let portions = portions(&whole);
        assert!(portions.len() >= 16);
        assert!(
            portions
                .iter()
                .all(|portion| bytes(portion) <= PORTION_BYTES)
        );
        assert_eq!(concat_batches(&whole.schema(), &portions).unwrap(), whole);
    }

    #[test]
    fn lim_7_1_a_small_batch_and_a_large_row_travel_whole() {
        for texts in [&[][..], &[1; 2048], &[PORTION_BYTES * 2]] {
            let whole = batch(texts);
            assert_eq!(portions(&whole), [whole]);
        }
    }

    #[test]
    fn lim_7_1_a_delivery_that_fails_stops() {
        let mut delivered = 0;
        let stopped = in_portions(&batch(&[4096; 2048]), &mut |_: &RecordBatch| {
            delivered += 1;
            Err(())
        });
        assert_eq!((stopped, delivered), (Err(()), 1));
    }
}
