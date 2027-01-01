//! The bytes of a batch as the limits count them (LIM-6.2).

use arrow::array::{ArrayData, RecordBatch};

/// The bytes of `batch` as LIM-6.2 counts them: the sum of the lengths of its buffers.
pub(in crate::query) fn buffer_bytes(batch: &RecordBatch) -> u64 {
    batch
        .columns()
        .iter()
        .map(|column| data_bytes(&column.to_data()))
        .fold(0, u64::saturating_add)
}

fn data_bytes(data: &ArrayData) -> u64 {
    let own = data
        .buffers()
        .iter()
        .map(arrow::buffer::Buffer::len)
        .chain(data.nulls().map(|nulls| nulls.buffer().len()))
        .map(|length| u64::try_from(length).unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add);
    data.child_data()
        .iter()
        .map(data_bytes)
        .fold(own, u64::saturating_add)
}
