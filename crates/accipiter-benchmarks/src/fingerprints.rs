//! What the fingerprint of a result costs for each row (RCP-3.3b): the reading of its values from
//! the Arrow batch, their canonical encoding, the element hash and the sum, on one core.

use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{Clock, ResultColumn, SystemClock};
use accipiter_receipt::batch_fingerprinter;
use arrow::array::{
    ArrayRef, Date32Array, Decimal128Array, Float64Array, Int64Array, RecordBatch, StringArray,
};
use serde_json::{Value, json};

/// The rows of one batch.
const BATCH_ROWS: u32 = 2_000;

/// The batches generated. A longer result goes through them again: the cost of a row does not
/// depend on the rows before it.
const BATCHES: u32 = 10;

/// A generated result: its columns and its batches.
pub struct GeneratedResult {
    columns: Vec<ResultColumn>,
    batches: Vec<RecordBatch>,
}

impl GeneratedResult {
    /// A result of `width` columns: an integer, a text, a decimal number, a floating-point number
    /// and a date, over and over; `None` when its batches cannot be built.
    #[must_use]
    pub fn of(width: usize) -> Option<Self> {
        let columns = (0..width)
            .map(|index| ResultColumn {
                name: format!("column_{index}"),
                logical_type: logical_type(index),
                nullable: false,
            })
            .collect();
        let batches = (0..BATCHES).map(|index| batch(index, width));
        Some(Self {
            columns,
            batches: batches.collect::<Option<_>>()?,
        })
    }

    /// The columns of a row.
    #[must_use]
    pub const fn width(&self) -> usize {
        self.columns.len()
    }

    /// The time of the fingerprint of at least `rows` rows, for each row; `None` when it cannot be
    /// computed.
    #[must_use]
    pub fn time_for_each_row(&self, clock: &SystemClock, rows: u32) -> Option<Duration> {
        let mut fingerprinter = batch_fingerprinter(&self.columns).ok()?;
        let batches = rows.div_ceil(BATCH_ROWS);
        let started = clock.now_monotonic();
        for (_, batch) in (0..batches).zip(self.batches.iter().cycle()) {
            fingerprinter.add(batch).ok()?;
        }
        let fingerprint = std::hint::black_box(fingerprinter.finish());
        let time = clock.now_monotonic().duration_since(started);
        drop(fingerprint);
        time.checked_div(batches * BATCH_ROWS)
    }
}

/// The logical type of the column `index`, as a plan writes it.
fn logical_type(index: usize) -> Value {
    match index % 5 {
        0 => json!({"kind": "integer", "bits": 64, "signed": true}),
        1 => json!({"kind": "text"}),
        2 => json!({"kind": "decimal", "precision": 18, "scale": 2}),
        3 => json!({"kind": "float", "bits": 64}),
        _ => json!({"kind": "date"}),
    }
}

/// The batch `index` of `width` columns, whose rows follow those of the batch before it.
fn batch(index: u32, width: usize) -> Option<RecordBatch> {
    let first = index * BATCH_ROWS;
    let columns = (0..width)
        .map(|column| Some((format!("column_{column}"), values(first, column)?)))
        .collect::<Option<Vec<_>>>()?;
    RecordBatch::try_from_iter(columns).ok()
}

/// The values of the column `column` in the batch whose first row is `first`.
fn values(first: u32, column: usize) -> Option<ArrayRef> {
    let rows = first..first + BATCH_ROWS;
    Some(match column % 5 {
        0 => Arc::new(Int64Array::from_iter_values(rows.map(i64::from))),
        1 => Arc::new(StringArray::from_iter_values(
            rows.map(|row| format!("generated text {row}")),
        )),
        2 => Arc::new(
            Decimal128Array::from_iter_values(rows.map(i128::from))
                .with_precision_and_scale(18, 2)
                .ok()?,
        ),
        3 => Arc::new(Float64Array::from_iter_values(rows.map(f64::from))),
        _ => Arc::new(Date32Array::from_iter_values(
            rows.map(|row| i32::try_from(row).unwrap_or(i32::MAX)),
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_width_has_a_time_for_each_row() {
        let clock = SystemClock::new();
        for width in [1, 10, 50] {
            let result = GeneratedResult::of(width).unwrap();
            assert_eq!(result.width(), width);
            assert!(result.time_for_each_row(&clock, 1).is_some(), "{width}");
        }
    }
}
