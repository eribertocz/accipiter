//! The compiler of the request path (`Compiler` of `accipiter-ports`): Menura's public `load`,
//! `compile`, `describe` and `explain` on the pinned model and publication (REC-6.1 to REC-6.3,
//! DIS-8.1a), and what the detailed levels of a receipt show of a plan (RCP-6.4a, RCP-6.5a).

mod detail;
mod documents;
mod elements;
mod facts;
mod filters;
mod names;
mod versions;

use std::sync::Arc;

pub(crate) use documents::security_context;

use accipiter_ports::{
    ActiveModel, AdoptedPublication, AskedFilter, CompileDiagnostic, CompileFailure,
    CompileRequest, CompiledPlan, Compiler, CompilerDocument, Explainer, FieldPrivacy, PlanDetail,
    PlanDocument, PlanVersions, PortFuture,
};
use menura_core::{
    CompileErrorDocument, CompileOptions, CompileResult, CompiledPlanDocument, Diagnostic, Handle,
    build_producer, compile, explain, plan_json, with_state,
};

use crate::inputs::LoadedModel;
use crate::{LoadedModels, MarkTable};

/// The compiler of the request path, with Menura's default options: the `duckdb` dialect and
/// the time limit of `compile` (REC-6.2). It keeps the table of personal-data marks with which
/// it masks the members of `asked.filters` (AUD-4.10, AUD-4.12), and reads the models from the
/// ones already loaded.
#[derive(Debug, Default)]
pub struct SemanticCompiler {
    loaded: Arc<LoadedModels>,
    marks: MarkTable,
}

impl SemanticCompiler {
    /// A compiler with its own loaded models, whose table of marks is computed at its first
    /// plan.
    #[must_use]
    pub fn new() -> Self {
        Self::sharing(Arc::default())
    }

    /// A compiler that shares the models `loaded`.
    #[must_use]
    pub fn sharing(loaded: Arc<LoadedModels>) -> Self {
        Self {
            marks: MarkTable::sharing(Arc::clone(&loaded)),
            loaded,
        }
    }

    /// The inputs of `request` (REC-6.1, REC-6.2).
    fn inputs(&self, request: &CompileRequest<'_>) -> Result<Inputs, CompileFailure> {
        let catalog = request.publication.catalog();
        let model = self
            .loaded
            .active(request.model, catalog)
            .ok_or(CompileFailure::Internal)?;
        Ok(Inputs {
            handle: with_state(&model.handle, catalog.state()),
            model,
            query: documents::query(request)?,
            context: documents::security_context(request.identity)?,
        })
    }
}

/// Over the same table of marks.
impl FieldPrivacy for SemanticCompiler {
    fn known_not_personal<'a>(
        &'a self,
        model: &'a ActiveModel,
        publication: &'a AdoptedPublication,
        references: &'a [String],
    ) -> PortFuture<'a, Vec<bool>> {
        self.marks
            .known_not_personal(model, publication, references)
    }
}

impl Compiler for SemanticCompiler {
    fn compile(&self, request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure> {
        let Inputs {
            model,
            handle,
            query,
            context,
        } = self.inputs(request)?;
        match compile(&handle, &query, &context, &options(request)).result {
            CompileResult::Plan(plan) => {
                let document = plan_json(&plan).map_err(|_| CompileFailure::Internal)?;
                Ok(CompiledPlan {
                    facts: facts::plan_facts(&plan, request.question, &model, &handle, &context)?,
                    document: PlanDocument::new(document.into_bytes()),
                })
            }
            CompileResult::Error(error) => Err(rejected(error)),
            _ => Err(CompileFailure::Internal),
        }
    }

    fn detail(
        &self,
        request: &CompileRequest<'_>,
        plan: &CompiledPlan,
    ) -> Result<PlanDetail, CompileFailure> {
        let marks = self.marks.marks(request.model, request.publication);
        detail::detail(&document(plan)?, &marks)
    }

    fn prepare<'a>(&'a self, request: &'a CompileRequest<'a>) -> PortFuture<'a, ()> {
        Box::pin(async move {
            let catalog = request.publication.catalog();
            if let Some(model) = self.loaded.active_awaited(request.model, catalog).await {
                model.inputs_awaited().await;
            }
        })
    }

    fn versions<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
        plan: &'a CompiledPlan,
    ) -> PortFuture<'a, PlanVersions> {
        Box::pin(async move {
            let catalog = request.publication.catalog();
            let model = self.loaded.active_awaited(request.model, catalog).await;
            versions::plan_versions(plan, model).await
        })
    }

    fn producer(&self) -> Option<String> {
        build_producer().map(|producer| facts::producer(&producer.compiler_version))
    }

    fn asked_filters(
        &self,
        request: &CompileRequest<'_>,
        plan: &CompiledPlan,
    ) -> Result<Vec<AskedFilter>, CompileFailure> {
        let marks = self.marks.marks(request.model, request.publication);
        filters::asked_filters(&document(plan)?, &marks)
    }
}

impl Explainer for SemanticCompiler {
    fn explain<'a>(
        &'a self,
        request: &'a CompileRequest<'a>,
    ) -> PortFuture<'a, Result<CompilerDocument, CompileFailure>> {
        Box::pin(async move {
            let catalog = request.publication.catalog();
            // It stays loaded, so what follows only reads it.
            self.loaded.active_awaited(request.model, catalog).await;
            self.explained(request)
        })
    }
}

impl SemanticCompiler {
    /// The explanation of `request`, whose model is loaded.
    fn explained(&self, request: &CompileRequest<'_>) -> Result<CompilerDocument, CompileFailure> {
        let inputs = self.inputs(request)?;
        let options = options(request);
        match explain(&inputs.handle, &inputs.query, &inputs.context, &options) {
            CompileResult::Plan(explanation) => plan_json(&explanation)
                .map(|text| CompilerDocument::new(text.into_bytes()))
                .map_err(|_| CompileFailure::Internal),
            CompileResult::Error(error) => Err(rejected(error)),
            _ => Err(CompileFailure::Internal),
        }
    }
}

/// The version of Menura (DIS-7.1); `None` only when it is not `MAJOR.MINOR.PATCH`.
#[must_use]
pub fn menura_version() -> Option<String> {
    build_producer().map(|producer| producer.compiler_version.to_string())
}

/// What Menura reads of a compile request.
struct Inputs {
    /// The pinned model, loaded without catalog state.
    model: LoadedModel,
    /// The pinned model, loaded with the catalog of the pinned publication.
    handle: Handle,
    /// The `menura.query` document.
    query: Vec<u8>,
    /// The `menura.security_context` document.
    context: Vec<u8>,
}

/// The compile error `error` of Menura, with every diagnostic in its order (REC-6.4).
pub(crate) fn rejected(error: CompileErrorDocument) -> CompileFailure {
    CompileFailure::Rejected {
        diagnostics: error.errors.into_iter().map(diagnostic).collect(),
        warnings: error
            .warnings
            .into_iter()
            .map(|warning| warning.code)
            .collect(),
    }
}

/// The Menura document of `plan`.
fn document(plan: &CompiledPlan) -> Result<CompiledPlanDocument, CompileFailure> {
    serde_json::from_slice(plan.document.bytes()).map_err(|_| CompileFailure::Internal)
}

/// The compile options of `request`: Menura's defaults, with the actor of its identity, which
/// Menura writes in its audit record only (IDN-8.2, Menura PLN-6.8).
fn options(request: &CompileRequest<'_>) -> CompileOptions {
    let mut options = CompileOptions::default();
    options.actor.clone_from(&request.identity.actor);
    options
}

/// The code of an element that the model marks unusable, whose message can name elements that are
/// not in the question (REC-6.4a).
const UNUSABLE_ELEMENT: &str = "E0H-01";

/// What is said of it instead (REC-6.4a).
const UNUSABLE_ELEMENT_MESSAGE: &str = "The model marks a requested element unusable; Menura \
    states the cause in its load warnings when it loads the model";

/// A diagnostic of Menura, unchanged: its code, its message and the JSON Pointer of its
/// location (REC-6.4, ERR-2.2). Only the message of an unusable element is another, and its own
/// goes no further than here (REC-6.4a).
fn diagnostic(diagnostic: Diagnostic) -> CompileDiagnostic {
    let message = if diagnostic.code == UNUSABLE_ELEMENT {
        UNUSABLE_ELEMENT_MESSAGE.to_owned()
    } else {
        diagnostic.message
    };
    CompileDiagnostic {
        code: diagnostic.code,
        message,
        location: diagnostic.location.map(|location| location.pointer),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use accipiter_contracts::documents::request::RequestForm;
    use accipiter_ports::{
        ActiveModel, AdoptedPublication, CatalogDocuments, Identity, IssuerId, Lane, ManifestId,
        ModelVersion, Subject, UserType, UtcTimestamp,
    };
    use serde_json::{Value, json};

    use super::*;

    /// Gives `check` the request of `question` by a user whose request `actor` makes.
    fn with_request(
        question: &RequestForm,
        actor: Option<&str>,
        check: impl FnOnce(&CompileRequest<'_>),
    ) {
        let model = ActiveModel::new(
            ModelVersion::new(&"a".repeat(64)).unwrap(),
            UtcTimestamp::from_unix_nanoseconds(0),
            Vec::new(),
        );
        let publication = AdoptedPublication::new(
            ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
            UtcTimestamp::from_unix_nanoseconds(0),
            CatalogDocuments::new(Vec::new(), Vec::new()),
        );
        let identity = Identity {
            issuer_id: IssuerId::new("company".to_owned()).unwrap(),
            subject: Subject::new("analyst-1".to_owned()).unwrap(),
            user_type: UserType::Internal,
            lane: Lane::new("screen".to_owned()),
            scopes: BTreeSet::new(),
            roles: BTreeSet::new(),
            attributes: BTreeMap::new(),
            actor: actor.map(str::to_owned),
            token_id: None,
            expires_at: UtcTimestamp::from_unix_nanoseconds(0),
        };
        check(&CompileRequest {
            model: &model,
            publication: &publication,
            question,
            time_zone: "UTC",
            reference_time: "2026-11-15T12:00:00Z",
            identity: &identity,
        });
    }

    #[test]
    fn idn_8_2_the_actor_is_the_compile_option_actor_and_nothing_else() {
        let question = RequestForm::Query(serde_json::Map::new());
        for actor in [None, Some("agent-1")] {
            with_request(&question, actor, |request| {
                let options = options(request);
                assert_eq!(options.actor.as_deref(), actor);
                let mut defaults = CompileOptions::default();
                defaults.actor.clone_from(&options.actor);
                assert_eq!(format!("{options:?}"), format!("{defaults:?}"));
            });
        }
    }

    #[test]
    fn rec_6_1_the_query_document_admits_the_subtotals_and_holds_the_question_unchanged() {
        let sets = json!({"sets": [["zone"], []], "output": "level"});
        let question = json!({"dimensions": ["customers.zone"], "nonportable_extensions": [{
            "vendor_name": "MENURA",
            "data": {"namespace": "menura", "version": 1, "grouping_sets": sets},
        }]});
        let form = RequestForm::Query(question.as_object().unwrap().clone());
        with_request(&form, None, |request| {
            let written: Value =
                serde_json::from_slice(&documents::query(request).unwrap()).unwrap();
            // The version of `menura.query` that admits `grouping_sets` (Menura QRY-4.7).
            assert_eq!(written["contract_version"], "1.5.0");
            assert_eq!(written["query"], question);
        });
    }
}
