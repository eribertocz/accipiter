//! The auditor and operator levels of a receipt (RCP-6.4a, RCP-6.5a): the user-level payload,
//! with what the clear part of the request's audit records states and what the plan, compiled
//! again from the sealed request, holds (RCP-5.2, RCP-5.2a). Every answer is recorded as an
//! `audit_read` record before it is delivered; if that record cannot be written, nothing is
//! delivered (RCP-6.6).

mod regeneration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AuditLink, AuditReadError, KeptRequest, PlanParameter, ReadAction, ReceiptOwner, StoreError,
};
use serde_json::{Map, Value, json};

use super::audit_reading::AuditCaller;
use super::{QueryPath, failures};
use regeneration::Regenerated;

pub(super) use regeneration::Unsealed;

/// The mark written in place of a parameter value (AUD-4.1, RCP-6.5a).
const MASKED: &str = "<masked>";

/// A kept receipt and the records of its request.
pub(super) struct KeptDetail {
    /// The payload of the user-level receipt.
    pub(super) payload: Map<String, Value>,
    /// The start record its `audit_link` names, and the end record after it.
    pub(super) request: KeptRequest,
}

/// Whose receipts a lookup may find.
#[derive(Clone, Copy)]
pub(super) enum Finder<'a> {
    /// Anyone's: an auditor (RCP-6.4a, RCP-6.7a).
    Anyone,
    /// Only the receipts of this owner (RCP-6.7a).
    Owner(&'a ReceiptOwner),
}

impl QueryPath {
    /// The full receipt of the request `requested`, a `request_id` as the client wrote it, for
    /// `caller`, who holds `accipiter:audit` (RCP-6.4a).
    ///
    /// # Errors
    ///
    /// The error document of the first failure, with the `request_id` of `caller`:
    /// `ACC_RCP_NOT_FOUND` for a request that is not kept, the codes of the regeneration
    /// (RCP-5.2, RCP-5.2a), and `ACC_AUD_UNAVAILABLE` when the `audit_read` record is not
    /// confirmed (RCP-6.6).
    pub async fn full_receipt(
        &self,
        caller: AuditCaller<'_>,
        requested: &str,
    ) -> Result<Map<String, Value>, Box<ErrorDocument>> {
        let (detail, regenerated) = self.regenerated(caller.request_id, requested).await?;
        let answer = full(&detail, &regenerated);
        self.record_detail_read(caller, ReadAction::GetFullReceipt, requested)
            .await?;
        Ok(answer)
    }

    /// The technical receipt of the request `requested` for `caller`, who holds
    /// `accipiter:operate` (RCP-6.5a).
    ///
    /// # Errors
    ///
    /// As [`Self::full_receipt`].
    pub async fn technical_receipt(
        &self,
        caller: AuditCaller<'_>,
        requested: &str,
    ) -> Result<Map<String, Value>, Box<ErrorDocument>> {
        let (detail, regenerated) = self.regenerated(caller.request_id, requested).await?;
        let answer = technical(&detail, &regenerated);
        self.record_detail_read(caller, ReadAction::GetTechnicalReceipt, requested)
            .await?;
        Ok(answer)
    }

    /// The kept receipt of `requested` and its plan compiled again, answering `reading`.
    async fn regenerated(
        &self,
        reading: RequestId,
        requested: &str,
    ) -> Result<(KeptDetail, Regenerated), Box<ErrorDocument>> {
        let detail = self
            .kept_detail(reading, requested, Finder::Anyone)
            .await?
            .ok_or_else(|| failure(ErrorCode::RcpNotFound, reading))?;
        let unsealed = self.unseal(&detail.request, reading).await?;
        let regenerated = self.regenerate(&detail.request, &unsealed, reading).await?;
        Ok((detail, regenerated))
    }

    /// The receipt kept under `requested` that `finder` may find, and the records of its
    /// request; `None` when the identifier is not a `request_id`, no such receipt is kept or
    /// its start record is not kept (RCP-6.4a, ERR-1.7).
    pub(super) async fn kept_detail(
        &self,
        reading: RequestId,
        requested: &str,
        finder: Finder<'_>,
    ) -> Result<Option<KeptDetail>, Box<ErrorDocument>> {
        let Ok(request_id) = RequestId::parse(requested) else {
            return Ok(None);
        };
        let kept = &self.components.kept_receipts;
        let receipt = match finder {
            Finder::Anyone => kept.find_any(request_id).await,
            Finder::Owner(owner) => kept.find(request_id, owner).await,
        };
        let Some(receipt) = receipt.map_err(|error| store_failure(error, reading))? else {
            return Ok(None);
        };
        let payload = self
            .components
            .receipts
            .payload(&receipt)
            .ok_or_else(|| failure(ErrorCode::Internal, reading))?;
        let link = audit_link(&payload).ok_or_else(|| failure(ErrorCode::Internal, reading))?;
        let request = self
            .components
            .regeneration
            .history
            .kept_request(&request_id.to_string(), &link)
            .await
            .map_err(|error| read_failure(error, reading))?;
        Ok(request.map(|request| KeptDetail { payload, request }))
    }

    /// Records the read of `requested` by `caller` through `action`, before its answer is
    /// delivered (RCP-6.6).
    async fn record_detail_read(
        &self,
        caller: AuditCaller<'_>,
        action: ReadAction,
        requested: &str,
    ) -> Result<(), Box<ErrorDocument>> {
        let mut filter = Map::new();
        filter.insert("request_id".to_owned(), json!(requested));
        self.record_read(caller, action, filter)
            .await
            .map_err(|error| read_failure(error, caller.request_id))
    }
}

/// The answer of RCP-6.4a.
fn full(detail: &KeptDetail, regenerated: &Regenerated) -> Map<String, Value> {
    let start = detail.request.start();
    let identity = start.get("identity");
    let member = |name: &str| identity.and_then(|identity| identity.get(name)).cloned();
    let mut answer = common(detail, regenerated);
    answer.insert(
        "identity".to_owned(),
        json!({
            "issuer_id": member("issuer_id"),
            "subject": member("subject"),
            "actor": member("actor"),
        }),
    );
    answer.insert("roles".to_owned(), clear(start, "roles"));
    answer.insert("scopes".to_owned(), clear(start, "scopes"));
    answer.insert("tables".to_owned(), Value::Array(regenerated.tables()));
    let plan = &regenerated.detail;
    answer.insert("lineage".to_owned(), plan.lineage.clone());
    answer.insert("explanation".to_owned(), plan.explanation.clone());
    answer.insert("warnings".to_owned(), plan.warnings.clone());
    answer
}

/// The answer of RCP-6.5a. A parameter value is shown only when the compiler gives it: the
/// comparisons it lists tie the parameter to fields none of which is personal; otherwise it is
/// the mark (AUD-4.9, AUD-4.12).
fn technical(detail: &KeptDetail, regenerated: &Regenerated) -> Map<String, Value> {
    let start = detail.request.start();
    let end = detail.request.end();
    let plan = start.get("plan");
    let plan_member = |name: &str| plan.and_then(|plan| plan.get(name)).cloned();
    let mut answer = common(detail, regenerated);
    answer.insert("sql".to_owned(), json!(regenerated.detail.sql));
    let parameters = regenerated.detail.parameters.iter().map(parameter);
    answer.insert("parameters".to_owned(), Value::Array(parameters.collect()));
    let timings = end.and_then(|end| end.get("timings_ms")).cloned();
    answer.insert("timings_ms".to_owned(), timings.unwrap_or(Value::Null));
    answer.insert(
        "executor".to_owned(),
        json!({
            "dialect": plan_member("dialect"),
            "data_source": plan_member("data_source"),
        }),
    );
    let outcome = end.and_then(|end| end.get("outcome")).map(|outcome| {
        json!({
            "status": outcome.get("status"),
            "code": outcome.get("code"),
        })
    });
    answer.insert("outcome".to_owned(), outcome.unwrap_or(Value::Null));
    answer
}

/// `receipt` and `regeneration_notice`, the members both levels begin with.
fn common(detail: &KeptDetail, regenerated: &Regenerated) -> Map<String, Value> {
    let mut answer = Map::new();
    answer.insert("receipt".to_owned(), Value::Object(detail.payload.clone()));
    answer.insert(
        "regeneration_notice".to_owned(),
        regenerated.notice.map_or(Value::Null, Value::from),
    );
    answer
}

/// One parameter, with its value or the mark (RCP-6.5a).
fn parameter(parameter: &PlanParameter) -> Value {
    json!({
        "position": parameter.position,
        "logical_type": parameter.logical_type,
        "value": parameter.value.clone().unwrap_or_else(|| Value::from(MASKED)),
    })
}

/// The member `name` of the clear part `record`, or `null`.
fn clear(record: &Map<String, Value>, name: &str) -> Value {
    record.get(name).cloned().unwrap_or(Value::Null)
}

/// The `audit_link` of a receipt payload (RCP-2.9).
pub(super) fn audit_link(payload: &Map<String, Value>) -> Option<AuditLink> {
    let link = payload.get("audit_link")?;
    Some(AuditLink {
        chain_id: link.get("chain_id")?.as_str()?.to_owned(),
        seq: std::num::NonZeroU64::new(link.get("seq")?.as_u64()?)?,
        hash: link.get("hash")?.as_str()?.to_owned(),
    })
}

/// The error document of `code`, answering `reading`.
pub(super) fn failure(code: ErrorCode, reading: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::code(code, reading))
}

/// The error document of a store that cannot be read.
fn store_failure(error: StoreError, reading: RequestId) -> Box<ErrorDocument> {
    failure(error.code(), reading)
}

/// The error document of an audit log that cannot be read or written.
pub(super) fn read_failure(error: AuditReadError, reading: RequestId) -> Box<ErrorDocument> {
    failure(error.code(), reading)
}
