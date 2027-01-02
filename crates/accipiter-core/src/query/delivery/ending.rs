//! How a started request ends: complete, with its receipt; failed; or cancelled; each with its end
//! record (REC-11, REC-12, stages 8 to 10).

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditEvent, CancelledBy, ReceiptFacts, ReceiptFailure, RequestEnd, RequestOutcome,
    ResultSummary, Status, UtcTimestamp,
};

use super::super::admission::Admitted;
use super::super::outlet::{Completed, Outlet};
use super::super::timings::{Stage, StageTimer};
use super::super::withdrawal::{Withdrawal, cancellation_code};
use super::super::{DataComponents, failures, records};
use super::obtaining::Obtained;

/// The end of a request that failed with `document`: the error to the client and the end
/// record with its exact code (REC-11.3).
pub(super) async fn failed(
    components: &DataComponents,
    started: &Admitted,
    document: ErrorDocument,
    outlet: &Outlet,
) -> RequestOutcome {
    let status = records::error_status(&document);
    outlet.fail(document.clone());
    let _ = components.audit.record(&end(started, status, None)).await;
    RequestOutcome::Failed(Box::new(document))
}

/// The end of a request that `withdrawal` ended before its result: cancelled, or failed when the
/// result of a job could not be kept (JOB-1.4, JOB-2.3a).
pub(super) async fn withdrawn(
    components: &DataComponents,
    started: &Admitted,
    withdrawal: &Withdrawal,
    outlet: &Outlet,
) -> RequestOutcome {
    match withdrawal.failure() {
        Some(code) => {
            let document = failures::job_stopped(code, started.received.request_id);
            failed(components, started, document, outlet).await
        }
        None => cancelled(components, started, withdrawal.by(), outlet).await,
    }
}

/// The end of a request cancelled by `by`: `ACC_LIM_SLOW_CLIENT` when a limit did it (LIM-7.3)
/// and `ACC_REC_CANCELLED` otherwise, to a client still there, and the end record with who
/// cancelled it (REC-12.2).
async fn cancelled(
    components: &DataComponents,
    started: &Admitted,
    by: CancelledBy,
    outlet: &Outlet,
) -> RequestOutcome {
    let code = cancellation_code(by);
    let document = failures::code(code, started.received.request_id);
    outlet.fail(document.clone());
    let status = Status::Cancelled {
        code: code.text().into(),
        by,
    };
    let _ = components.audit.record(&end(started, status, None)).await;
    RequestOutcome::Cancelled(Box::new(document))
}

/// Stages 8 to 10 of a complete result: the receipt, then the end record, then the receipt to
/// the client. Without either, the result ends with an explicit error and no receipt
/// (REC-11.5, RCP-4.7). Returns how the request ended.
pub(super) async fn complete(
    components: &DataComponents,
    started: &Admitted,
    obtained: &Obtained,
    outlet: &Outlet,
) -> RequestOutcome {
    let request_id = started.received.request_id;
    let Some(receipt_facts) = receipt_facts(components, started, obtained) else {
        let document = failures::code(ErrorCode::Internal, request_id);
        return failed(components, started, document, outlet).await;
    };
    let receipt = match sign(components, started, &receipt_facts).await {
        Ok(receipt) => receipt,
        Err(failure) => {
            let document = failures::code(failure.code(), request_id);
            return failed(components, started, document, outlet).await;
        }
    };
    let summary = ResultSummary {
        rows: obtained.facts.rows,
        bytes: obtained.facts.bytes,
        cache: obtained.cache,
        result_fingerprint: receipt_facts.fingerprint.clone(),
        receipt_id: request_id.to_string(),
        shared_execution: obtained.shared,
    };
    match components
        .audit
        .record(&end(started, Status::Ok, Some(summary)))
        .await
    {
        Ok(_) => {
            components.count_usage(started);
            let completed = Completed {
                facts: obtained.facts.clone(),
                cache_key: started.plan.facts.cache_key.clone(),
                engine_version: receipt_facts.engine_version,
            };
            outlet.complete(receipt, completed).await;
            RequestOutcome::Succeeded
        }
        Err(error) => {
            let document = failures::code(error.code(), request_id);
            outlet.fail(document.clone());
            RequestOutcome::Failed(Box::new(document))
        }
    }
}

/// What the receipt of the complete result of `started` states (RCP-2.1): what was pinned, with
/// the facts of its manifest; `None` for a publication without them.
fn receipt_facts(
    components: &DataComponents,
    started: &Admitted,
    obtained: &Obtained,
) -> Option<ReceiptFacts> {
    let facts = &started.plan.facts;
    let manifest = started.publication.manifest()?;
    Some(ReceiptFacts {
        request_id: started.received.request_id,
        session_id: started.pinned.session_id.clone(),
        past_session: started.pinned.past_session,
        computed_at: obtained.facts.computed_at,
        delivered_at: components.clock.now_utc(),
        model: started.pinned.model.clone(),
        manifest_id: started.pinned.manifest_id.clone(),
        published_at: manifest.published_at.clone(),
        readable_until: manifest.readable_until,
        retention_ends_at: retention_end(started, components.audit_retention_days),
        tables_read: manifest.tables_read(&facts.tables_read).cloned().collect(),
        reference_time: started.pinned.reference_time.clone(),
        time_zone: started.pinned.time_zone.clone(),
        columns: facts.columns.clone(),
        rows: obtained.facts.rows,
        fingerprint: obtained.facts.fingerprint.clone(),
        page_fingerprint: started.question.page_fingerprint(),
        dialect: facts.dialect.clone(),
        engine_version: match started.question.collected() {
            Some(collected) => collected.result.engine_version.clone(),
            None => started.executor.engine_version().to_owned(),
        },
        cache: obtained.cache,
        start_record: started.start_record.clone(),
    })
}

/// The end of the retention of the audit log for the start record of `started` (RCP-2.8): the
/// start of its period, 00:00:00Z of the UTC day of its instant, plus `days` days of 86400 s
/// (decision 0101).
fn retention_end(started: &Admitted, days: std::num::NonZeroU32) -> UtcTimestamp {
    const DAY: i128 = 86_400 * 1_000_000_000;
    let instant = started.start_record.recorded_at.unix_nanoseconds();
    let period_start = instant.div_euclid(DAY) * DAY;
    UtcTimestamp::from_unix_nanoseconds(period_start + i128::from(days.get()) * DAY)
}

/// Stage 8: the receipt of `facts`, timed (AUD-3.1).
async fn sign(
    components: &DataComponents,
    started: &Admitted,
    facts: &ReceiptFacts,
) -> Result<SignedReceipt, ReceiptFailure> {
    let _stage = timed(components, started, Stage::Receipt);
    components.receipts.issue(facts).await
}

/// Starts timing `stage` of `started` (AUD-3.1).
pub(super) fn timed(components: &DataComponents, started: &Admitted, stage: Stage) -> StageTimer {
    started.received.timings.start(stage, &components.clock)
}

/// The end record of a started request, with the time of each stage that started (AUD-3.1)
/// and the codes of the warnings of its plan (REC-11.3, REC-6.6).
pub(super) fn end(started: &Admitted, status: Status, result: Option<ResultSummary>) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context: started.context.clone(),
        status,
        result,
        timings_ms: started.received.timings.milliseconds(),
        warnings: started.plan.facts.warnings.clone(),
    })
}
