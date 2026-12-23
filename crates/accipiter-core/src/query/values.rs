//! "Values of a field" (DIS-5): a query whose question the core writes, through the complete
//! request path, with its start and end records and its receipt (DIS-1.7a). Refused before it
//! starts, it has instead the one record of a discover function, with its body sealed; that
//! refusal is answered as the one of a query is.

use std::sync::Arc;

use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    DiscoverSettings, Identity, RequestOutcome, Scope, ScopeInsufficient, SealedContent,
    SecurityContext, ValuesAsked,
};
use serde_json::{Map, Value};

use super::discover_record::OpenRecord;
use super::question::{FieldValues, Question};
use super::refusal::Refusal;
use super::{DiscoverChecked, DiscoverReceived, QueryPath, ResultStream};

impl QueryPath {
    /// Checks that the caller of `received` holds every one of `scopes` (DIS-5.2). A rejection
    /// is recorded like any other (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first missing scope.
    pub async fn require_every_discover_scope(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        for scope in scopes {
            let one = std::slice::from_ref(scope);
            self.require_discover_scopes(received, identity, one)
                .await?;
        }
        Ok(())
    }

    /// Runs "values of a field" for `received` of `identity`, whose body is `body`. `check`
    /// reads it once the limits admitted the request, before anything is pinned (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, recorded with its exact code: a limit, the
    /// refusal of `check`, the pin, the field (DIS-5.3a) or the compilation of its question.
    pub async fn field_values(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        check: impl FnOnce(
            &DiscoverSettings,
        ) -> Result<DiscoverChecked<ValuesAsked>, Box<ErrorDocument>>,
    ) -> Result<ResultStream, Box<ErrorDocument>> {
        let mut record = received.record(Some(identity));
        record.end.sealed =
            body.map(|body| SealedContent::of_body(body.clone(), SecurityContext::of(identity)));
        let components = Arc::clone(&self.components);
        let mut open = OpenRecord::new(components, record, self.deliveries.begin());
        let question = || {
            let settings = &self.components.discover.settings;
            let checked = self.read_request(&received.received, || check(settings));
            let DiscoverChecked { ticket, request } = checked.map_err(Refusal::from)?;
            Ok(Question::Values(Arc::new(FieldValues::new(
                request, ticket,
            ))))
        };
        let mut refused = match self.run(&received.received, identity, question).await {
            Ok(stream) => {
                open.counted_elsewhere();
                return Ok(stream);
            }
            Err(refused) => refused,
        };
        open.refused(&refused);
        let document = self
            .refuse_discover(received, identity, open, refused.refusal)
            .await;
        refused
            .progress
            .end(RequestOutcome::Failed(document.clone()))
            .await;
        Err(document)
    }
}
