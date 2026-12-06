//! The compiler of the request path (`Compiler` of `accipiter-ports`): Menura's public `load`,
//! `compile` and `describe` on the pinned model and publication (REC-6.1 to REC-6.3).

mod documents;
mod facts;

use accipiter_ports::{
    CompileDiagnostic, CompileFailure, CompileRequest, CompiledPlan, Compiler, PlanDocument,
};
use menura_core::{
    CompileOptions, CompileResult, Diagnostic, LoadOptions, compile, load, plan_json,
};

/// The compiler of the request path, with Menura's default options: the `duckdb` dialect and
/// the time limit of `compile` (REC-6.2).
#[derive(Debug, Clone, Copy, Default)]
pub struct SemanticCompiler;

impl Compiler for SemanticCompiler {
    fn compile(&self, request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure> {
        let catalog = request.publication.catalog();
        let handle = load(
            request.model.content(),
            catalog.schema(),
            Some(catalog.state()),
            &LoadOptions::default(),
        )
        .map_err(|_| CompileFailure::Internal)?;
        let query = documents::query(request)?;
        let context = documents::security_context(request.identity)?;
        let options = CompileOptions {
            actor: request.identity.actor.clone(),
            ..CompileOptions::default()
        };
        match compile(&handle, &query, &context, &options).result {
            CompileResult::Plan(plan) => {
                let document = plan_json(&plan).map_err(|_| CompileFailure::Internal)?;
                Ok(CompiledPlan {
                    facts: facts::plan_facts(&plan, &handle, &context)?,
                    document: PlanDocument::new(document.into_bytes()),
                })
            }
            CompileResult::Error(error) => Err(CompileFailure::Rejected {
                diagnostics: error.errors.into_iter().map(diagnostic).collect(),
                warnings: error
                    .warnings
                    .into_iter()
                    .map(|warning| warning.code)
                    .collect(),
            }),
        }
    }
}

/// A diagnostic of Menura, unchanged: its code, its message and the JSON Pointer of its
/// location (REC-6.4, ERR-2.2).
fn diagnostic(diagnostic: Diagnostic) -> CompileDiagnostic {
    CompileDiagnostic {
        code: diagnostic.code,
        message: diagnostic.message,
        location: diagnostic.location.map(|location| location.pointer),
    }
}
