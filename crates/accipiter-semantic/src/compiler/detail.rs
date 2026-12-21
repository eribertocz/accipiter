//! What the auditor and operator levels of a receipt show of a Menura plan (RCP-6.4a,
//! RCP-6.5a): its SQL, its parameters without their values, and its `lineage`, `explanation` and
//! `warnings` as `menura.compiled_plan` has them, unchanged.

use accipiter_ports::{CompileFailure, PlanDetail, PlanDocument, PlanParameter};
use menura_core::CompiledPlanDocument;
use serde::Serialize;
use serde_json::Value;

/// The detail of the plan document `plan`. The value of each parameter is left out: Menura
/// 1.5.0 lists no comparison that ties a parameter to fields or metrics, so every value is
/// masked (AUD-4.9).
pub(super) fn detail(plan: &PlanDocument) -> Result<PlanDetail, CompileFailure> {
    let plan: CompiledPlanDocument =
        serde_json::from_slice(plan.bytes()).map_err(|_| CompileFailure::Internal)?;
    let parameters = plan
        .parameters
        .iter()
        .map(|parameter| {
            Ok(PlanParameter {
                position: parameter.position,
                logical_type: value(&parameter.logical_type)?,
            })
        })
        .collect::<Result<_, CompileFailure>>()?;
    Ok(PlanDetail {
        sql: plan.sql.clone(),
        parameters,
        lineage: value(&plan.lineage)?,
        explanation: value(&plan.explanation)?,
        warnings: value(&plan.warnings)?,
    })
}

/// The JSON form of a member of the plan.
fn value<T: Serialize>(member: &T) -> Result<Value, CompileFailure> {
    serde_json::to_value(member).map_err(|_| CompileFailure::Internal)
}
