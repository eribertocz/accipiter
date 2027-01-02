//! The tools about the installation and the values: the capabilities, the freshness of the data,
//! the values of a field and the search by value (DIS-5, DIS-6, DIS-7, DIS-9).

use accipiter_contracts::common::ResultFormat;
use accipiter_core::interfaces::DiscoverSettings;
use accipiter_core::{DiscoverFunction, OfferedFunctions, ResultItem, ResultStream};
use accipiter_functions::freshness::freshness_value;
use accipiter_functions::values::{read_value_search, read_values};
use accipiter_functions::{RequestBody, read_ticket, result_value};

use super::{Answer, Call};
use crate::tool::Tool;

impl Call {
    /// The capabilities of the caller: the tools of its list, and rows only as JSON (MCP-3.8).
    pub(super) async fn capabilities(&self) -> Answer {
        let function = DiscoverFunction::new(self.tool.operation());
        let received = self.discover_as(function.without_model().without_quota());
        let offered = OfferedFunctions {
            functions: Tool::of(&self.identity).map(Tool::name).collect(),
            result_formats: vec![ResultFormat::Json],
        };
        let check = || read_ticket(Ok(self.ticket()), self.request_id());
        let path = &self.shared.path;
        let answer = path.capabilities(&received, &self.identity, offered, check);
        self.document(&answer.await?)
    }

    /// The freshness of the datasets of the caller (DIS-6.1a).
    pub(super) async fn freshness(&self) -> Answer {
        let received = self.discover();
        let check = || read_ticket(Ok(self.ticket()), self.request_id());
        let path = &self.shared.path;
        let answer = path.freshness(&received, &self.identity, check);
        Ok(freshness_value(&answer.await?))
    }

    /// The values of a field, which has its own limit and so is always delivered whole
    /// (DIS-5.3a).
    pub(super) async fn field_values(&self) -> Answer {
        let bytes = self.body(&self.arguments)?;
        let received = self.discover();
        let mut limit = None;
        let check = |settings: &DiscoverSettings| {
            let body = RequestBody::Read(&bytes);
            let checked = read_values(body, Ok(None), settings, self.request_id())?;
            limit = Some(checked.request.limit);
            Ok(checked)
        };
        let body = Some(&self.arguments);
        let path = &self.shared.path;
        let stream = path
            .field_values(&received, &self.identity, body, check)
            .await?;
        self.values(stream, limit).await
    }

    /// The document of the values that `stream` delivers, at most `limit`, once their receipt is
    /// kept (API-4.1).
    async fn values(&self, mut stream: ResultStream, limit: Option<u32>) -> Answer {
        let mut batches = Vec::new();
        loop {
            match stream.next().await {
                Some(ResultItem::Batch(batch)) => batches.push(batch),
                Some(ResultItem::Receipt(receipt)) => {
                    let columns = stream.columns();
                    let id = self.request_id();
                    let document = result_value(id, &columns, &batches, &receipt, limit)
                        .map_err(|_| self.internal())?;
                    let path = &self.shared.path;
                    path.keep_receipt(id, &self.identity, &receipt).await?;
                    return Ok(document);
                }
                Some(ResultItem::Error(document)) => return Err(Box::new(document)),
                // The values of a field never become a job.
                None | Some(ResultItem::Moved(_) | ResultItem::Bytes(_)) => {
                    return Err(self.internal());
                }
            }
        }
    }

    /// Where a value appears (DIS-9.4a).
    pub(super) async fn search_values(&self) -> Answer {
        let bytes = self.body(&self.arguments)?;
        let received = self.discover();
        let body = Some(&self.arguments);
        let path = &self.shared.path;
        let answer = path.search_values(&received, &self.identity, body, |searches| {
            read_value_search(RequestBody::Read(&bytes), Ok(None), searches)
        });
        self.document(&answer.await?)
    }
}
