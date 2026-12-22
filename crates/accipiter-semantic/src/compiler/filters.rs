//! The members of `asked.filters` of a Menura plan (AUD-4.11, AUD-4.12): copied from its
//! `filter_terms` (PLN-9 of Menura 1.6.0), never by reading the filter expression (PRI-5), with
//! the values masked per term from the table of personal-data marks.

use accipiter_ports::{AskedFilter, CompileFailure, FilterValue};
use menura_core::{CompiledPlanDocument, FilterTerm};
use serde_json::Value;

use crate::PersonalDataMarks;

/// The prefix of a field in the `objects` of a term, as in `dependencies` (PLN-9.2, DEP-2).
const FIELD: &str = "field:";

/// One member per term of `plan`, in its order; `[]` for a plan with no term (AUD-4.11).
///
/// # Errors
///
/// [`CompileFailure::Internal`] for a plan without `filter_terms` (a contract older than 1.5.0)
/// or a term that names a parameter position the plan does not have.
pub(super) fn asked_filters(
    plan: &CompiledPlanDocument,
    marks: &PersonalDataMarks,
) -> Result<Vec<AskedFilter>, CompileFailure> {
    let terms = plan.filter_terms.as_ref().ok_or(CompileFailure::Internal)?;
    terms.iter().map(|term| member(plan, term, marks)).collect()
}

/// The member of `term`: its fields without the prefix `field:`, its operator, `inlined`, and
/// the value bound at each of its positions, or the mark when any of its fields is personal or
/// unknown to `marks` (AUD-4.11, AUD-4.12, AUD-4.9).
fn member(
    plan: &CompiledPlanDocument,
    term: &FilterTerm,
    marks: &PersonalDataMarks,
) -> Result<AskedFilter, CompileFailure> {
    let masked = is_masked(term, marks);
    let values = term
        .parameters
        .iter()
        .map(|position| {
            let parameter = plan
                .parameters
                .iter()
                .find(|parameter| parameter.position == *position)
                .ok_or(CompileFailure::Internal)?;
            Ok(if masked {
                FilterValue::Masked
            } else {
                FilterValue::Bound(parameter.value.clone())
            })
        })
        .collect::<Result<Vec<_>, CompileFailure>>()?;
    Ok(AskedFilter {
        fields: term
            .objects
            .iter()
            .map(|object| object.strip_prefix(FIELD).unwrap_or(object).to_owned())
            .collect(),
        operator: operator(term)?,
        values,
        inlined: term.inlined,
    })
}

/// Whether the values of `term` are masked: one of its objects is not a field, or is a field
/// that is personal or unknown to `marks` (AUD-4.12, AUD-4.9).
pub(super) fn is_masked(term: &FilterTerm, marks: &PersonalDataMarks) -> bool {
    term.objects.iter().any(|object| {
        object
            .strip_prefix(FIELD)
            .is_none_or(|field| marks.is_personal_field(field))
    })
}

/// The operator of `term`, as Menura writes it (PLN-9.3).
fn operator(term: &FilterTerm) -> Result<String, CompileFailure> {
    match serde_json::to_value(term.operator) {
        Ok(Value::String(text)) => Ok(text),
        _ => Err(CompileFailure::Internal),
    }
}
