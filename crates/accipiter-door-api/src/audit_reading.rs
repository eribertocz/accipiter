//! The reads of the audit log: `POST /v1/audit/search`, `GET /v1/audit/mine`,
//! `POST /v1/audit/verify` and `GET /v1/usage` (AUD-8.1a, AUD-8.2a, AUD-8.3a, AUD-8.5a).
//!
//! The door reads the request and writes the answer as JSON; the core records the read and then
//! reads (AUD-2.4).

mod request;

use accipiter_contracts::codes::AlarmCode;
use accipiter_contracts::common::Door;
use accipiter_core::{
    AuditCaller, AuditReadAnswer, AuditReadRequest, Discrepancy, Identity, QueryPath, RequestId,
    UsageEntry, Verification,
};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::responses::{internal, problem_of, with_body};
use crate::served::ServedFunction;

/// The media type of every answer.
const JSON: &str = "application/json";

/// One read of the audit log, as the door received it.
pub(crate) struct ReadCall<'a> {
    pub(crate) path: &'a QueryPath,
    pub(crate) identity: &'a Identity,
    pub(crate) function: ServedFunction,
    pub(crate) query: Option<&'a str>,
    pub(crate) body: &'a [u8],
    pub(crate) request_id: RequestId,
}

/// The answer of the read `call`.
pub(crate) async fn answer(call: &ReadCall<'_>) -> Response {
    let read = match call.function {
        ServedFunction::SearchAudit => request::search(call.body).map(AuditReadRequest::Search),
        ServedFunction::MyQueries => request::mine(call.query).map(AuditReadRequest::Mine),
        ServedFunction::Usage => request::usage(call.query).map(AuditReadRequest::Usage),
        _ => request::verify(call.body).map(AuditReadRequest::Verify),
    };
    let request = match read {
        Ok(request) => request,
        Err(code) => return problem_of(code, call.request_id, Map::new()),
    };
    let caller = AuditCaller {
        request_id: call.request_id,
        door: Door::Api,
        identity: call.identity,
    };
    match call.path.read_audit(caller, request).await {
        Ok(answer) => respond(&content(answer)),
        Err(failure) => problem_of(failure.code(), call.request_id, Map::new()),
    }
}

/// The JSON of `answer`.
fn content(answer: AuditReadAnswer) -> Value {
    match answer {
        AuditReadAnswer::Search(page) => json!({
            "records": page.records,
            "next_cursor": page.next_cursor,
        }),
        AuditReadAnswer::Mine(page) => json!({
            "queries": page.queries,
            "next_cursor": page.next_cursor,
        }),
        AuditReadAnswer::Usage(counts) => json!({
            "metrics": counts.metrics.iter().map(usage_entry).collect::<Vec<_>>(),
            "dimensions": counts.dimensions.iter().map(usage_entry).collect::<Vec<_>>(),
        }),
        AuditReadAnswer::Verify(verification) => verification_content(&verification),
    }
}

fn usage_entry(entry: &UsageEntry) -> Value {
    json!({
        "day": entry.day,
        "door": entry.door,
        "name": entry.name,
        "requests": entry.requests,
        "errors": entry.errors,
    })
}

/// `intact` with the open chains, or `broken` with the code, the first discrepancy and the open
/// chains (AUD-8.3a). A discrepancy holds `chain_id` and `seq` for a record and `seal_seq` for a
/// seal.
fn verification_content(verification: &Verification) -> Value {
    let Some(discrepancy) = &verification.discrepancy else {
        return json!({ "status": "intact", "open_chains": verification.open_chains });
    };
    let found = match discrepancy {
        Discrepancy::Record {
            kind,
            chain_id,
            seq,
        } => json!({ "kind": kind.name(), "chain_id": chain_id, "seq": seq }),
        Discrepancy::Seal { kind, seal_seq } => {
            json!({ "kind": kind.name(), "seal_seq": seal_seq })
        }
    };
    json!({
        "status": "broken",
        "code": AlarmCode::AudIntegrityBroken.text(),
        "discrepancy": found,
        "open_chains": verification.open_chains,
    })
}

/// The answer 200 with the JSON `content`.
fn respond(content: &Value) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
        Err(_) => internal(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_core::DiscrepancyKind;

    #[test]
    fn aud_8_3a_a_broken_answer_names_the_code_and_the_discrepancy() {
        let broken = Verification {
            discrepancy: Some(Discrepancy::Seal {
                kind: DiscrepancyKind::SealSignature,
                seal_seq: 4,
            }),
            open_chains: vec!["b".to_owned()],
        };
        assert_eq!(
            verification_content(&broken),
            json!({
                "status": "broken",
                "code": "ACC_AUD_INTEGRITY_BROKEN",
                "discrepancy": { "kind": "seal_signature", "seal_seq": 4 },
                "open_chains": ["b"],
            })
        );
        let intact = Verification {
            discrepancy: None,
            open_chains: Vec::new(),
        };
        assert_eq!(
            verification_content(&intact),
            json!({ "status": "intact", "open_chains": [] })
        );
    }
}
