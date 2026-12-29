use std::sync::Arc;

use arrow::array::Int64Array;
use arrow::datatypes::{DataType, Field, Schema};

use super::*;

/// A batch of the column `n`.
fn batch(values: &[i64]) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("n", DataType::Int64, false)]);
    let values = Arc::new(Int64Array::from(values.to_vec()));
    RecordBatch::try_new(Arc::new(schema), vec![values]).unwrap()
}

/// The rows kept of `batches` and their number, with the limits `max_rows` and `max_bytes`.
fn kept(batches: &[&[i64]], max_rows: u64, max_bytes: u64) -> (Option<Value>, u64) {
    let mut rows = Rows::new(InlineLimits {
        max_rows,
        max_bytes,
    });
    for values in batches {
        rows.add(&batch(values)).unwrap();
    }
    (rows.kept.map(Value::Array), rows.count)
}

#[test]
fn mcp_4_3_the_limit_of_rows_is_exact() {
    let batches: [&[i64]; 2] = [&[1, 2], &[3]];
    let (rows, count) = kept(&batches, 3, 1024);
    assert_eq!(rows.unwrap().as_array().unwrap().len(), 3);
    assert_eq!(count, 3);
    assert_eq!(kept(&batches, 2, 1024), (None, 3));
}

#[test]
fn mcp_4_3_the_limit_of_bytes_is_that_of_the_canonical_rows() {
    let batches: [&[i64]; 2] = [&[1, 22], &[333]];
    let (rows, _) = kept(&batches, 3, 1024);
    let bytes = length(canonical_json(&rows.clone().unwrap()).unwrap().len());
    assert_eq!(kept(&batches, 3, bytes), (rows, 3));
    assert_eq!(kept(&batches, 3, bytes - 1), (None, 3));
}

#[test]
fn mcp_4_3_a_result_without_rows_is_inline() {
    assert_eq!(kept(&[], 1, 1024), (Some(json!([])), 0));
}
