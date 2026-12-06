//! The values of an Arrow batch, as the fingerprint takes them (RCP-3.3), checked against the
//! columns of the plan (REC-8.5).
//!
//! Each logical type has exactly one Arrow type, the one the executors deliver (Menura
//! EXE-3.1); a column of another type, a NULL in a column that is not nullable, another number
//! of columns or another name is a result that does not match the plan.

mod scalar;

use arrow::array::{Array, ListArray, RecordBatch};

use crate::fingerprint::{Column, LogicalType, Value};

/// The batch does not match the columns of the plan (REC-8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mismatch;

/// The rows of `batch`, each with its values in the order of `columns`.
///
/// # Errors
///
/// [`Mismatch`] when the batch does not have exactly the columns of `columns`.
pub(crate) fn rows(batch: &RecordBatch, columns: &[Column]) -> Result<Vec<Vec<Value>>, Mismatch> {
    let schema = batch.schema();
    if schema.fields().len() != columns.len() {
        return Err(Mismatch);
    }
    let mut values = Vec::with_capacity(columns.len());
    for (index, column) in columns.iter().enumerate() {
        if schema.field(index).name() != &column.name {
            return Err(Mismatch);
        }
        let array = batch.column(index);
        if !column.nullable && array.null_count() > 0 {
            return Err(Mismatch);
        }
        values.push(column_values(array.as_ref(), &column.logical_type)?.into_iter());
    }
    Ok((0..batch.num_rows())
        .map(|_| values.iter_mut().filter_map(Iterator::next).collect())
        .collect())
}

/// The values of `array`, a column of `logical_type`.
fn column_values(array: &dyn Array, logical_type: &LogicalType) -> Result<Vec<Value>, Mismatch> {
    match logical_type {
        LogicalType::List { element } => {
            let list = array.as_any().downcast_ref::<ListArray>().ok_or(Mismatch)?;
            (0..list.len())
                .map(|row| {
                    if list.is_null(row) {
                        Ok(Value::Null)
                    } else {
                        column_values(list.value(row).as_ref(), element).map(Value::List)
                    }
                })
                .collect()
        }
        scalar_type => scalar::values(array, scalar_type),
    }
}
