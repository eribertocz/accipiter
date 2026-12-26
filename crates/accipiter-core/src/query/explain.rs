//! The explanation of a question by the compiler (DIS-8.1, DIS-8.1a): checked and pinned as a
//! query is, compiled with the security context of the caller, and never executed.

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_ports::{CompileFailure, CompileRequest, CompilerDocument, Identity};
use serde_json::{Map, Value};

use super::pinning::{Pin, pin};
use super::refusal::RefusedAt;
use super::{DiscoverReceived, QueryPath, Stage, failures, records};

impl QueryPath {
    /// The explanation of the question of `received`, which `check` reads from `body` once the
    /// limits admitted the request (DIS-3.1c). It leaves once its `audit_read` record, with the
    /// request in the sealed part only, is confirmed; so does the error of a question the
    /// compiler rejects, which was read all the same (DIS-8.1).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, with the end record of any other function; or
    /// the error of the compilation, as a query gets it (DIS-8.1a).
    pub async fn explain(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        check: impl FnOnce() -> Result<Request, Box<ErrorDocument>>,
    ) -> Result<CompilerDocument, Box<ErrorDocument>> {
        let mut open = self.open_discover(received, identity, body);
        let mut context = records::context(&received.received, Some(identity));
        // Held until the record is written: the request is in progress until then (LIM-4.3).
        let mut slot = None;
        let ended = async {
            slot = Some(self.limit(&received.received, identity, true)?);
            let request = self.read_request(&received.received, check)?;
            let stage = self.time(&received.received, Stage::Pin);
            let components = &self.components;
            let pinned = pin(
                components,
                identity,
                &request,
                &received.received,
                &mut context,
            );
            let pinned = pinned.await;
            drop(stage);
            let model = pinned.as_ref().ok().map(|pin| pin.facts.model.clone());
            open.pinned_as_query(model, context.session_id.clone());
            self.explained(received, identity, &request, &pinned?).await
        }
        .await;
        self.conclude(received, identity, open, ended).await?
    }

    /// What the compiler answers of `request` over `pinned`: its explanation or the error of the
    /// question.
    async fn explained(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        request: &Request,
        pinned: &Pin,
    ) -> Result<Result<CompilerDocument, Box<ErrorDocument>>, RefusedAt> {
        let request_id = received.request_id();
        let _stage = self.time(&received.received, Stage::Compile);
        let asked = CompileRequest {
            model: &pinned.model,
            publication: &pinned.publication,
            question: &request.form,
            time_zone: &pinned.facts.time_zone,
            reference_time: &pinned.facts.reference_time,
            identity,
        };
        match self.components.discover.explainer.explain(&asked).await {
            Ok(explanation) => Ok(Ok(explanation)),
            Err(CompileFailure::Rejected { diagnostics, .. }) => {
                let document = failures::compilation(&diagnostics, request_id);
                Ok(Err(Box::new(document)))
            }
            Err(CompileFailure::Internal) => {
                let document = failures::code(ErrorCode::Internal, request_id);
                Err(RefusedAt::ByWork(document.into()))
            }
        }
    }
}
