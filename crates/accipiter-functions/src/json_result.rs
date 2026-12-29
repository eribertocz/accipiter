//! The `accipiter.result` document of a complete result in the `json` format: its columns, its
//! rows and its receipt (API-3.9, API-4.1, `contracts/result.md`).
//!
//! The document is built whole, in canonical JSON (RFC 8785), before any byte is sent: it is
//! never left halfway (API-3.9), and the same result gives the same bytes (ENG-4.1).

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::result::QueryResult;
use accipiter_contracts::{Contract, RequestId, SignedReceipt};
use accipiter_core::interfaces::ResultColumn;
use arrow::array::RecordBatch;
use serde_json::{Map, Value};

use crate::json_values::{ValueError, column_values};

/// The bytes of [`result_value`], in canonical JSON.
///
/// # Errors
///
/// Those of [`result_value`], and [`ValueError`] when the document has no canonical form.
pub fn result_document(
    request_id: RequestId,
    columns: &[ResultColumn],
    batches: &[RecordBatch],
    receipt: &SignedReceipt,
    values_limit: Option<u32>,
) -> Result<Vec<u8>, ValueError> {
    let document = result_value(request_id, columns, batches, receipt, values_limit)?;
    canonical_json(&document)
        .map(String::into_bytes)
        .map_err(|_| ValueError)
}

/// The `accipiter.result` document of the request `request_id`, with the columns
/// `columns`, the rows of `batches` in order and the signed `receipt`.
/// `values_limit` is the limit of a request for the values of a field: only then the document
/// states whether there may be more, which is whether the rows reach it (DIS-5.3a).
///
/// # Errors
///
/// [`ValueError`] when a column has a type the contract does not write.
pub fn result_value(
    request_id: RequestId,
    columns: &[ResultColumn],
    batches: &[RecordBatch],
    receipt: &SignedReceipt,
    values_limit: Option<u32>,
) -> Result<Value, ValueError> {
    let mut rows = Vec::new();
    for batch in batches {
        rows.extend(batch_rows(batch)?);
    }
    let mut document = Map::new();
    if let Some(limit) = values_limit {
        let reached = u32::try_from(rows.len()).map_or(true, |rows| rows >= limit);
        document.insert("may_have_more".to_owned(), Value::from(reached));
    }
    document.insert("contract".to_owned(), Value::from(QueryResult::NAME));
    document.insert(
        "contract_version".to_owned(),
        Value::from(QueryResult::VERSION),
    );
    document.insert("request_id".to_owned(), Value::from(request_id.to_string()));
    document.insert("columns".to_owned(), columns_value(columns)?);
    document.insert("rows".to_owned(), Value::Array(rows));
    document.insert("receipt".to_owned(), Value::from(receipt.as_str()));
    Ok(Value::Object(document))
}

/// The member `columns` of a result with the columns `columns`.
///
/// # Errors
///
/// [`ValueError`] when a column has no logical type.
pub fn columns_value(columns: &[ResultColumn]) -> Result<Value, ValueError> {
    let columns = columns.iter().map(column).collect::<Result<_, _>>()?;
    Ok(Value::Array(columns))
}

/// The rows of `batch`, each an array of its values in column order.
///
/// # Errors
///
/// [`ValueError`] when a column has a type the contract does not write.
pub fn batch_rows(batch: &RecordBatch) -> Result<Vec<Value>, ValueError> {
    let mut columns = batch
        .columns()
        .iter()
        .map(|array| column_values(array.as_ref()).map(Vec::into_iter))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((0..batch.num_rows())
        .map(|_| Value::Array(columns.iter_mut().filter_map(Iterator::next).collect()))
        .collect())
}

/// One column: `name`, `type` (the `kind` of its logical type), `nullable` and the parameters of
/// its logical type, with Menura's names.
fn column(column: &ResultColumn) -> Result<Value, ValueError> {
    let Value::Object(mut members) = logical_type(&column.logical_type)? else {
        return Err(ValueError);
    };
    members.insert("name".to_owned(), Value::from(column.name.as_str()));
    members.insert("nullable".to_owned(), Value::from(column.nullable));
    Ok(Value::Object(members))
}

/// A logical type as the plan writes it, `kind` and its parameters, written as the contract
/// writes it: `type` and the parameters; an `element` the same way.
fn logical_type(written: &Value) -> Result<Value, ValueError> {
    let Value::Object(plan) = written else {
        return Err(ValueError);
    };
    let mut members = Map::new();
    for (name, value) in plan {
        match name.as_str() {
            "kind" => members.insert("type".to_owned(), value.clone()),
            "element" => members.insert("element".to_owned(), logical_type(value)?),
            _ => members.insert(name.clone(), value.clone()),
        };
    }
    if members.contains_key("type") {
        Ok(Value::Object(members))
    } else {
        Err(ValueError)
    }
}

#[cfg(test)]
mod tests;
