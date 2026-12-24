//! What the caller may ask of the model a request pinned (DIS-1.1): the description of the
//! compiler, made with the caller's own security context at each request.

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    ActiveModel, CatalogDocuments, CompileFailure, DescribeAnswer, DescribeFailure,
    DescribeRequest, DescribedModel, Identity, ModelDescription,
};

use super::refusal::Refusal;
use super::{DataComponents, failures};

/// The description of `model`, read against `catalog`, for `identity`.
///
/// # Errors
///
/// The error a query of `identity` gets when the compiler does not admit its security context
/// (DIS-1.8), the code of the registry, or `ACC_INTERNAL` for a pinned model that cannot be read.
pub(super) async fn describe(
    components: &DataComponents,
    identity: &Identity,
    model: &ActiveModel,
    catalog: &CatalogDocuments,
    request_id: RequestId,
) -> Result<ModelDescription, Refusal> {
    let request = DescribeRequest {
        model: DescribedModel::Read(model),
        catalog,
        identity,
    };
    match components.discover.describer.describe(request).await {
        Ok(DescribeAnswer::Described(description)) => Ok(description),
        Ok(DescribeAnswer::Unreadable) => {
            Err(failures::code(ErrorCode::Internal, request_id).into())
        }
        Err(failure) => Err(description_failure(failure, request_id)),
    }
}

/// The error of a `failure` of the description, for the request `request_id` (DIS-1.8).
pub(super) fn description_failure(failure: DescribeFailure, request_id: RequestId) -> Refusal {
    match failure {
        DescribeFailure::Compiler(CompileFailure::Rejected {
            diagnostics,
            warnings,
        }) => Refusal {
            warnings,
            ..failures::compilation(&diagnostics, request_id).into()
        },
        DescribeFailure::Compiler(CompileFailure::Internal) => {
            failures::code(ErrorCode::Internal, request_id).into()
        }
        DescribeFailure::Registry(error) => failures::code(error.code(), request_id).into(),
    }
}
