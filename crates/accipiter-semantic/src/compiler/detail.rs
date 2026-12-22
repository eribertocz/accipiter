//! What the auditor and operator levels of a receipt show of a Menura plan (RCP-6.4a,
//! RCP-6.5a): its SQL, its parameters, and its `lineage`, `explanation` and `warnings` as
//! `menura.compiled_plan` has them, unchanged.

use accipiter_ports::{CompileFailure, PlanDetail, PlanParameter};
use menura_core::CompiledPlanDocument;
use serde::Serialize;
use serde_json::Value;

use super::filters::is_masked;
use crate::PersonalDataMarks;

/// The detail of `plan`. The value of a parameter is given only when the `filter_terms` of the
/// plan tie its position to at least one term, and every term that names it reads only fields
/// that are not personal by `marks`; otherwise it is masked, as for a plan that lists no term
/// (RCP-6.5a, AUD-4.9, AUD-4.12).
pub(super) fn detail(
    plan: &CompiledPlanDocument,
    marks: &PersonalDataMarks,
) -> Result<PlanDetail, CompileFailure> {
    let parameters = plan
        .parameters
        .iter()
        .map(|parameter| {
            Ok(PlanParameter {
                position: parameter.position,
                logical_type: value(&parameter.logical_type)?,
                value: is_shown(plan, parameter.position, marks).then(|| parameter.value.clone()),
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

/// Whether the value at `position` is shown: some term names it, and no term that names it is
/// masked.
fn is_shown(plan: &CompiledPlanDocument, position: u64, marks: &PersonalDataMarks) -> bool {
    let Some(terms) = &plan.filter_terms else {
        return false;
    };
    let mut naming = terms
        .iter()
        .filter(|term| term.parameters.contains(&position))
        .peekable();
    naming.peek().is_some() && naming.all(|term| !is_masked(term, marks))
}

/// The JSON form of a member of the plan.
fn value<T: Serialize>(member: &T) -> Result<Value, CompileFailure> {
    serde_json::to_value(member).map_err(|_| CompileFailure::Internal)
}
