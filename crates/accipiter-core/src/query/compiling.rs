//! Stage 5 of a data request: compile, and choose the executor of the plan (REC-6).

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::request::Request;
use accipiter_ports::{
    AskedFilter, CompileFailure, CompileRequest, CompiledPlan, Executor, Identity, PlanFacts,
    PlanVersions,
};

use super::pinning::Pin;
use super::refusal::Refusal;
use super::timings::Stage;
use super::{DataComponents, Received, failures};

/// The executor of the dialect and the data source of the plan, among those of the lane of
/// `identity` (LIM-2.5).
pub(super) fn executor_of(
    components: &DataComponents,
    facts: &PlanFacts,
    identity: &Identity,
    request_id: RequestId,
) -> Result<Arc<dyn Executor>, Refusal> {
    components
        .executors
        .iter()
        .filter(|executor| executor.runs_in(&identity.lane))
        .find(|executor| executor.serves(&facts.dialect, &facts.data_source))
        .cloned()
        .ok_or_else(|| failures::code(ErrorCode::RecNoExecutor, request_id).into())
}

/// What stage 5 gives.
pub(super) struct Compiled {
    pub(super) plan: CompiledPlan,
    pub(super) filters: Vec<AskedFilter>,
    pub(super) versions: PlanVersions,
}

/// Stage 5: the question goes to the compiler unchanged, with what stage 4 pinned (REC-6.1);
/// the compiler also gives the members of `asked.filters` of the plan (AUD-4.11), and what the
/// plan states of the versions of its data (CCH-2.4c).
pub(super) async fn compile(
    components: &DataComponents,
    received: &Received,
    identity: &Identity,
    request: &Request,
    pinned: &Pin,
) -> Result<Compiled, Refusal> {
    let request_id = received.request_id;
    let _stage = received.timings.start(Stage::Compile, &components.clock);
    let compile_request = CompileRequest {
        model: &pinned.model,
        publication: &pinned.publication,
        question: &request.form,
        time_zone: &pinned.facts.time_zone,
        reference_time: &pinned.facts.reference_time,
        identity,
    };
    components.compiler.prepare(&compile_request).await;
    let compiled = components
        .compiler
        .compile(&compile_request)
        .and_then(|plan| {
            let filters = components.compiler.asked_filters(&compile_request, &plan)?;
            Ok((plan, filters))
        });
    match compiled {
        Ok((plan, filters)) => Ok(Compiled {
            versions: components.compiler.versions(&compile_request, &plan).await,
            plan,
            filters,
        }),
        Err(CompileFailure::Rejected {
            diagnostics,
            warnings,
        }) => Err(Refusal {
            document: Box::new(failures::compilation(&diagnostics, request_id)),
            exact: None,
            warnings,
            model: None,
        }),
        Err(CompileFailure::Internal) => {
            Err(failures::code(ErrorCode::Internal, request_id).into())
        }
    }
}
