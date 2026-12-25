//! One execution, as the request path asks for it: a plan, the adopted publication, the limits
//! of the request and its cancellation; and what both modes do before and after the engine
//! (EXD-4.1, EXD-4.6, EXD-4.7, EXD-5.5).

use accipiter_ports::{Clock, ExecutionLimits};
use arrow::array::RecordBatch;
use arrow::datatypes::SchemaRef;

use crate::ducklake::check_versions;
use crate::failure::{ExecutionError, SourcedFailure};
use crate::messages::{EffectiveLimits, WorkerQuery};
use crate::meter::Cancellation;
use crate::plan::ExecutablePlan;
use crate::publication::{NeededTables, Publication, SourceKeys, sources_for, unreadable_source};
use crate::results::{conform, result_schema};

/// One execution of a plan.
#[derive(Debug, Clone, Copy)]
pub struct ExecutionRequest<'a> {
    /// The plan, as Menura compiled it.
    pub plan: &'a ExecutablePlan,
    /// The publication adopted for the request (PRI-8).
    pub publication: &'a Publication,
    /// The limits of the execution, from the limits component (LIM-1.1, LIM-6.1).
    pub limits: &'a ExecutionLimits,
    /// Its cancellation (EXD-6.3).
    pub cancellation: &'a Cancellation,
    /// The keys of encrypted sources (EXD-4.13).
    pub keys: &'a dyn SourceKeys,
}

/// What the engine receives for `request` (EXD-1.3) and the schema its result must have
/// (EXD-5.5).
///
/// # Errors
///
/// The errors of [`sources_for`], a source that cannot be read by its name; then [`ExecutionError::VersionMismatch`] when the version
/// guarantee does not hold (EXD-4.6), and [`ExecutionError::ResultSchemaMismatch`] for a result
/// column with no Arrow type.
pub fn prepare(
    request: &ExecutionRequest<'_>,
    clock: &dyn Clock,
) -> Result<(WorkerQuery, SchemaRef), SourcedFailure> {
    let plan = request.plan;
    let sources = plan.needed_sources();
    let needed = NeededTables {
        sources: &sources,
        all_listed: plan.cache_key.data_versions.is_some(),
        data_source: &plan.data_source,
    };
    let publication = sources_for(request.publication, &needed, clock.now_utc(), request.keys)
        .map_err(|error| SourcedFailure {
            source: (error == ExecutionError::SourceUnavailable)
                .then(|| unreadable_source(request.publication, &needed, request.keys))
                .flatten(),
            error,
        })?;
    check_versions(
        request.publication,
        &sources,
        plan.cache_key.data_versions.as_deref(),
    )?;
    let schema =
        result_schema(&plan.result_schema).map_err(|_| ExecutionError::ResultSchemaMismatch)?;
    let query = WorkerQuery {
        sql: plan.sql.clone(),
        parameters: plan.parameters.clone(),
        limits: EffectiveLimits::from(request.limits),
        publication,
    };
    Ok((query, schema))
}

/// `batch` with the types of `schema` (EXD-5.5, REC-8.5).
///
/// # Errors
///
/// [`ExecutionError::ResultSchemaMismatch`] when it does not match.
pub fn conformed(batch: &RecordBatch, schema: &SchemaRef) -> Result<RecordBatch, ExecutionError> {
    conform(batch, schema).map_err(|_| ExecutionError::ResultSchemaMismatch)
}
