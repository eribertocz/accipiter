//! The tool `query`: the request the door writes for the core, and its result with its rows, or
//! without any when it passes a limit of this door (MCP-3.8, MCP-4.3, MCP-4.4).

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_core::interfaces::ResultColumn;
use accipiter_core::{Received, ResultItem, ResultStream};
use accipiter_functions::query::read_request;
use accipiter_functions::{RequestBody, ValueError, batch_rows, columns_value, rejection_document};
use arrow::array::RecordBatch;
use serde_json::{Value, json};

use super::{Answer, Call};
use crate::settings::InlineLimits;

impl Call {
    /// The result of the question, once its receipt is kept (API-4.1).
    pub(super) async fn query(&self) -> Answer {
        let request = self.question().await?;
        let path = &self.shared.path;
        let mut stream = path
            .query(&self.records(), &self.identity, &request)
            .await?;
        let (rows, receipt) = self.read_result(&mut stream).await?;
        let document = rows
            .document(self.request_id(), &stream.columns(), &receipt)
            .map_err(|_| self.internal())?;
        path.keep_receipt(self.request_id(), &self.identity, &receipt)
            .await?;
        Ok(document)
    }

    /// The request as the query of the API door leaves it in the audit log: its purpose says what
    /// it is, so it has no action (AUD-2.1a).
    fn records(&self) -> Received {
        self.received.to_function(self.tool.purpose(), None)
    }

    /// The question of the arguments, with what the door writes itself (MCP-3.8): `arrow` is how
    /// the core delivers it, without the limit of rows of a `json` result.
    async fn question(&self) -> Result<Request, Box<ErrorDocument>> {
        let mut members = self.arguments.clone();
        for (name, value) in [
            ("contract", "accipiter.request"),
            ("contract_version", "1.0.0"),
            ("result_format", "arrow"),
        ] {
            members.insert(name.to_owned(), json!(value));
        }
        let body = self.body(&members)?;
        let path = &self.shared.path;
        let received = self.records();
        let read = path.read_request(&received, || {
            read_request(Ok(None), RequestBody::Read(&body))
        });
        match read {
            Ok(request) => Ok(request),
            Err(rejection) => {
                let document = rejection_document(&rejection, self.request_id());
                path.record_rejected(&received, Some(&self.identity), &document)
                    .await;
                Err(document)
            }
        }
    }

    /// Reads `stream` to its end, with its receipt: that of the whole result, whether its rows are
    /// delivered or not.
    async fn read_result(
        &self,
        stream: &mut ResultStream,
    ) -> Result<(Rows, SignedReceipt), Box<ErrorDocument>> {
        let mut rows = Rows::new(self.shared.inline);
        loop {
            match stream.next().await {
                Some(ResultItem::Batch(batch)) => rows.add(&batch).map_err(|_| self.internal())?,
                Some(ResultItem::Receipt(receipt)) => return Ok((rows, receipt)),
                Some(ResultItem::Error(document)) => return Err(Box::new(document)),
                // No tool takes a job: the door never says that it can answer one.
                None | Some(ResultItem::Moved(_) | ResultItem::Bytes(_)) => {
                    return Err(self.internal());
                }
            }
        }
    }
}

/// The rows of a result, kept only while they are within the limits of the door.
struct Rows {
    limits: InlineLimits,
    /// The number of rows of the whole result.
    count: u64,
    /// The bytes of the canonical form of the rows, with their separators and their brackets.
    bytes: u64,
    /// The rows; `None` once a limit is passed.
    kept: Option<Vec<Value>>,
}

impl Rows {
    const fn new(limits: InlineLimits) -> Self {
        Self {
            limits,
            count: 0,
            // The opening bracket: each row counts what follows it, a separator or the closing one.
            bytes: 1,
            kept: Some(Vec::new()),
        }
    }

    /// Counts the rows of `batch`, and keeps them while the result is within its limits.
    fn add(&mut self, batch: &RecordBatch) -> Result<(), ValueError> {
        self.count = self.count.saturating_add(length(batch.num_rows()));
        if self.count > self.limits.max_rows {
            self.kept = None;
        }
        let Some(kept) = &mut self.kept else {
            return Ok(());
        };
        for row in batch_rows(batch)? {
            let text = canonical_json(&row).map_err(|_| ValueError)?;
            self.bytes = self.bytes.saturating_add(length(text.len()) + 1);
            if self.bytes > self.limits.max_bytes {
                self.kept = None;
                return Ok(());
            }
            kept.push(row);
        }
        Ok(())
    }

    /// The document of the result (MCP-4.3, MCP-4.4).
    fn document(
        self,
        request_id: RequestId,
        columns: &[ResultColumn],
        receipt: &SignedReceipt,
    ) -> Result<Value, ValueError> {
        Ok(json!({
            "columns": columns_value(columns)?,
            "inline": self.kept.is_some(),
            "receipt": receipt.as_str(),
            "request_id": request_id.to_string(),
            "result_ref": null,
            "row_count": self.count,
            "rows": self.kept,
        }))
    }
}

fn length(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
