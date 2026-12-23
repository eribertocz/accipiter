//! "Values of a field" (DIS-5): a query whose question the core writes, through the complete
//! request path, with its start and end records and its receipt (DIS-1.7a). Refused before it
//! starts, it has instead the one record of a discover function, with its body sealed.

use std::sync::Arc;

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{DiscoverSettings, Identity, RequestOutcome, ValuesAsked};

use super::discover::Record;
use super::question::{FieldValues, Question};
use super::refusal::{Refusal, Refused};
use super::{DiscoverAsked, DiscoverReceived, QueryPath, ResultStream};

impl QueryPath {
    /// Runs "values of a field" for `received` of `identity`, which presents the ticket and the
    /// body `asked`. `read` reads that body once the limits admitted the request, before
    /// anything is pinned (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, recorded with its exact code: a limit, the
    /// refusal of `read`, the pin, the field (DIS-5.3a) or the compilation of its question.
    pub async fn field_values(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        asked: DiscoverAsked<'_>,
        read: impl FnOnce(&DiscoverSettings) -> Result<ValuesAsked, Box<ErrorDocument>>,
    ) -> Result<ResultStream, Box<ErrorDocument>> {
        let question = || {
            let values = read(&self.components.discover.settings).map_err(Refusal::from)?;
            let values = FieldValues::new(values, asked.ticket.cloned());
            Ok(Question::Values(Arc::new(values)))
        };
        let refused = match self.run(&received.received, identity, question).await {
            Ok(stream) => return Ok(stream),
            Err(refused) => refused,
        };
        let Refused {
            refusal,
            context,
            mut progress,
        } = *refused;
        let mut record = Record::new(received, Some(identity));
        record.seal(asked.body, identity);
        record.end.context = context;
        record.end.model.clone_from(&refusal.model);
        let document = self.refuse_discover(record, refusal).await;
        progress.end(RequestOutcome::Failed(document.clone())).await;
        Err(document)
    }
}
