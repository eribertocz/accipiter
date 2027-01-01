//! The error documents of the data request path (ERR-1.3, ERR-2), and the technical log of
//! their detail (ERR-1.6).

use accipiter_contracts::codes::{COMPILATION_CLASS, ErrorCode, RUNTIME_CLASS, RUNTIME_MESSAGE};
use accipiter_contracts::documents::error::{
    Diagnostic, ErrorContract, ErrorDocument, ErrorSource,
};
use accipiter_contracts::failure::{AccipiterError, unexpected_failure};
use accipiter_contracts::telemetry::{METRIC_TARGET, RESTRICTED_TARGET};
use accipiter_contracts::{ContractVersion, NonEmptyText, RequestId};
use accipiter_ports::{CompileDiagnostic, ExecutionFailure, LimitRejection};
use serde_json::Map;

/// The `contract_version` of the documents built here.
const CONTRACT_VERSION: &str = "1.0.0";

/// The document of an Accipiter error, `ACC_INTERNAL` if it cannot be built (ERR-1.9).
pub(super) fn document(error: AccipiterError, request_id: RequestId) -> ErrorDocument {
    error
        .document()
        .unwrap_or_else(|failure| unexpected_failure(&failure, request_id))
}

/// The document of `code` for the request `request_id`.
pub(super) fn code(code: ErrorCode, request_id: RequestId) -> ErrorDocument {
    document(AccipiterError::new(code, request_id), request_id)
}

/// The `retry_after_seconds` of a job that ended because its user stores too much: the next result
/// to expire is not known when it ends.
const QUOTA_RETRY_SECONDS: u64 = 60;

/// The document of a job whose run ends because of `code` (JOB-1.4, JOB-2.3a).
pub(super) fn job_stopped(code: ErrorCode, request_id: RequestId) -> ErrorDocument {
    let error = AccipiterError::new(code, request_id);
    let error = match code {
        ErrorCode::JobUserQuota => error.with_retry_after_seconds(QUOTA_RETRY_SECONDS),
        _ => error,
    };
    document(error, request_id)
}

/// The document of a limit that refused, with when to retry (LIM-1.3, ERR-2.4).
pub(super) fn limit(rejection: LimitRejection, request_id: RequestId) -> ErrorDocument {
    let error = AccipiterError::new(rejection.code(), request_id);
    let error = match rejection.retry_after_seconds() {
        Some(seconds) => error.with_retry_after_seconds(seconds),
        None => error,
    };
    document(error, request_id)
}

/// The document of a compilation error: every diagnostic of Menura unchanged and in its order;
/// `code`, `message` and `location` repeat those of the first (REC-6.4, ERR-2.3).
pub(super) fn compilation(
    diagnostics: &[CompileDiagnostic],
    request_id: RequestId,
) -> ErrorDocument {
    let converted: Option<Vec<Diagnostic>> = diagnostics
        .iter()
        .map(|diagnostic| {
            Some(Diagnostic {
                code: NonEmptyText::try_from(diagnostic.code.clone()).ok()?,
                message: NonEmptyText::try_from(diagnostic.message.clone()).ok()?,
                location: diagnostic.location.clone(),
                additional: Map::new(),
            })
        })
        .collect();
    let Some(converted) = converted else {
        return code(ErrorCode::Internal, request_id);
    };
    let Some(first) = converted.first().cloned() else {
        return code(ErrorCode::Internal, request_id);
    };
    menura_document(
        first.code,
        first.message,
        first.location,
        Some(converted),
        request_id,
    )
    .unwrap_or_else(|| code(ErrorCode::Internal, request_id))
}

/// The document of a failed execution (REC-8.3, EXD-6.5, ERR-1.3). The original message of the
/// data store goes only to the technical log, tied to the request (ERR-1.6).
pub(super) fn execution(failure: &ExecutionFailure, request_id: RequestId) -> ErrorDocument {
    match failure {
        ExecutionFailure::Accipiter(error_code) => code(*error_code, request_id),
        // The source is for its circuit breaker alone (LIM-9.1a).
        ExecutionFailure::SourceUnavailable { .. } => {
            code(ErrorCode::ExdSourceUnavailable, request_id)
        }
        ExecutionFailure::Engine {
            code: error_code,
            detail,
        } => {
            tracing::error!(
                target: RESTRICTED_TARGET,
                request_id = %request_id,
                code = error_code.text(),
                detail = detail.restricted_detail()
            );
            code(*error_code, request_id)
        }
        ExecutionFailure::Execution(execution_code) => document(
            AccipiterError::from_executor(*execution_code, request_id),
            request_id,
        ),
        ExecutionFailure::Runtime(runtime_code) => runtime(runtime_code, request_id),
        ExecutionFailure::Cancelled => code(ErrorCode::RecCancelled, request_id),
        ExecutionFailure::ResultSchemaMismatch => schema_mismatch(request_id),
    }
}

/// Counts the alarm `alarm_type` on `accipiter_alarms_total` (OPS-5.7).
pub(super) fn alarm(alarm_type: &'static str) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = alarm_type,
        value = 1_u64
    );
}

/// `ACC_REC_RESULT_SCHEMA_MISMATCH`, with its alarm (REC-8.5, OPS-5.7).
pub(super) fn schema_mismatch(request_id: RequestId) -> ErrorDocument {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = "result_schema_mismatch",
        value = 1_u64
    );
    code(ErrorCode::RecResultSchemaMismatch, request_id)
}

/// A Menura code raised while the query ran, other than `REXE` (ERR-1.3, decision 0083).
fn runtime(runtime_code: &str, request_id: RequestId) -> ErrorDocument {
    NonEmptyText::try_from(runtime_code.to_owned())
        .ok()
        .and_then(|text| {
            let message = NonEmptyText::try_from(RUNTIME_MESSAGE.to_owned()).ok()?;
            let mut document = menura_document(text, message, None, None, request_id)?;
            document.class = RUNTIME_CLASS;
            Some(document)
        })
        .unwrap_or_else(|| code(ErrorCode::Internal, request_id))
}

/// A document with `source = "menura"` and the class of the compilation codes.
fn menura_document(
    code: NonEmptyText,
    message: NonEmptyText,
    location: Option<String>,
    diagnostics: Option<Vec<Diagnostic>>,
    request_id: RequestId,
) -> Option<ErrorDocument> {
    Some(ErrorDocument {
        contract: ErrorContract,
        contract_version: ContractVersion::try_from(CONTRACT_VERSION.to_owned()).ok()?,
        code,
        class: COMPILATION_CLASS,
        source: ErrorSource::Menura,
        message,
        request_id: request_id.into(),
        location,
        retry_after_seconds: None,
        diagnostics,
        additional: Map::new(),
    })
}
