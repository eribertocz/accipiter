//! The fields of a record that come from its event (AUD-3.1, AUD-3.5), and the clear content of
//! its sealed part (AUD-3.2). The chain fields, the contract and the instant are added by
//! [`crate::chain`]; the sealed part is encrypted by [`crate::group`] once the position of the
//! record is known (AUD-5.2b).

use std::borrow::Cow;

use serde::Serialize;
use serde_json::{Map, Value, json};

use accipiter_contracts::documents::audit_record::{AuditKind, Phase};
use accipiter_ports::{
    AdminAction, AlarmChange, Asked, AskedFilter, AuditError, AuditEvent, AuditRead, CancelledBy,
    DroppedScope, FilterValue, Form, Pinned, Plan, RecordedIdentity, RequestContext, RequestEnd,
    RequestStart, ResultSummary, SealedContent, SecurityRecord, Status, SystemAction, SystemEvent,
    UserType,
};

mod cache;
mod circuit;
mod function;
mod issuers;

/// How a dropped scope that is not a scope of the service is recorded (IDN-1.7).
const FOREIGN_SCOPE: &str = "<foreign>";

/// The action of the start-up record, the first of every chain (AUD-6.2).
const STARTUP: &str = "startup";

/// The fields of the start-up record.
pub(crate) fn startup() -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    body.insert("asked".to_owned(), json!({ "action": STARTUP }));
    body.insert("outcome".to_owned(), outcome(&Status::Ok, None));
    Ok(body)
}

/// The action of the record of an alarm (OPS-5.7).
const ALARM: &str = "alarm";

/// The fields of the record of an alarm of type `alarm` that opens (`open`) or closes: `asked`
/// holds the action `alarm` and the type as its target, and `outcome` the status `ok` and the
/// state, with no detail (OPS-5.7, AUD-3.5).
pub(crate) fn alarm(alarm: &str, open: bool) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    body.insert(
        "asked".to_owned(),
        json!({ "action": ALARM, "target": alarm }),
    );
    let state = if open { "open" } else { "closed" };
    body.insert(
        "outcome".to_owned(),
        json!({ "status": "ok", "alarm": state }),
    );
    Ok(body)
}

/// The fields of the record of `event`.
pub(crate) fn body(event: &AuditEvent) -> Result<Map<String, Value>, AuditError> {
    match event {
        AuditEvent::RequestStart(start) => request_start(start),
        AuditEvent::RequestEnd(end) => request_end(end),
        AuditEvent::Rejection { context, code } => {
            let mut body = request(context, Phase::End)?;
            body.insert(
                "outcome".to_owned(),
                outcome(
                    &Status::Error {
                        code: Cow::Borrowed(code),
                    },
                    None,
                ),
            );
            Ok(body)
        }
        AuditEvent::SessionEnd(end) => function::session_end(end),
        AuditEvent::DiscoverEnd(end) => function::discover_end(end),
        AuditEvent::AdminStart(action) => admin(action, Phase::Start),
        AuditEvent::AdminEnd { action, status } => {
            let mut body = admin(action, Phase::End)?;
            let mut outcome = outcome(status, None);
            cache::add_mark(&mut outcome, action);
            body.insert("outcome".to_owned(), outcome);
            Ok(body)
        }
        AuditEvent::System(event) => system(event),
        AuditEvent::PublicationWithdrawn(withdrawal) => cache::withdrawn(withdrawal),
        AuditEvent::AuditRead(read) => audit_read(read),
        AuditEvent::Alarm(event) => alarm(event.alarm_type, event.change == AlarmChange::Opened),
        AuditEvent::SourceCircuit { source, opened } => circuit::changed(source, *opened),
        AuditEvent::AuditExpired { periods } => {
            let mut body = Map::new();
            insert(&mut body, "kind", &AuditKind::System)?;
            body.insert(
                "asked".to_owned(),
                json!({ "action": "audit_expired", "periods": periods }),
            );
            body.insert("outcome".to_owned(), outcome(&Status::Ok, None));
            Ok(body)
        }
        AuditEvent::Security(event) => security(event),
        AuditEvent::IssuersChanged { changes } => issuers::issuers_changed(changes),
    }
}

/// The document the sealed part of the record of `event` encrypts: the request and the security
/// context of a start record, or the body and that context of the one record of a discover
/// function or of an explanation (AUD-3.2, DIS-1.7a, DIS-8.1); `None` for a record with nothing to seal (AUD-5.2b).
pub(crate) fn sealed(event: &AuditEvent) -> Option<Value> {
    match event {
        AuditEvent::RequestStart(start) => start.sealed.as_ref().map(SealedContent::document),
        AuditEvent::DiscoverEnd(end) => end.sealed.as_ref().map(SealedContent::document),
        AuditEvent::AuditRead(read) => read.sealed.as_ref().map(SealedContent::document),
        _ => None,
    }
}

/// The `audit_read` record of a read (AUD-2.4): who read, at which door, and in `asked` the
/// `operationId` of the function and the filter used. It is written before the read, so it has
/// no outcome.
fn audit_read(read: &AuditRead) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::AuditRead)?;
    insert(&mut body, "request_id", &read.request_id.to_string())?;
    insert(&mut body, "door", &read.door)?;
    add_identity(&mut body, &read.identity);
    body.insert(
        "asked".to_owned(),
        json!({ "action": read.action.operation(), "filter": read.filter }),
    );
    Ok(body)
}

fn insert<T: Serialize + ?Sized>(
    body: &mut Map<String, Value>,
    name: &str,
    value: &T,
) -> Result<(), AuditError> {
    let value = serde_json::to_value(value).map_err(|_| AuditError::Internal)?;
    body.insert(name.to_owned(), value);
    Ok(())
}

fn request(context: &RequestContext, phase: Phase) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::Request)?;
    insert(&mut body, "phase", &phase)?;
    insert(&mut body, "purpose", &context.purpose)?;
    insert(&mut body, "request_id", &context.request_id.to_string())?;
    insert(&mut body, "door", &context.door)?;
    if let Some(lane) = &context.lane {
        insert(&mut body, "lane", lane)?;
    }
    if let Some(identity) = &context.identity {
        add_identity(&mut body, identity);
    }
    if let Some(session_id) = &context.session_id {
        body.insert("session_id".to_owned(), json!(session_id.as_str()));
    }
    Ok(body)
}

fn add_identity(body: &mut Map<String, Value>, identity: &RecordedIdentity) {
    let user_type = match identity.user_type {
        UserType::Internal => "internal",
        UserType::External => "external",
        UserType::Machine => "machine",
    };
    body.insert(
        "identity".to_owned(),
        json!({
            "issuer_id": identity.issuer_id,
            "subject": identity.subject,
            "user_type": user_type,
            "actor": identity.actor,
            "token_id": identity.token_id,
        }),
    );
    body.insert("scopes".to_owned(), json!(identity.scopes));
    body.insert("roles".to_owned(), json!(identity.roles));
    body.insert(
        "attribute_names".to_owned(),
        json!(identity.attribute_names),
    );
}

fn request_start(start: &RequestStart) -> Result<Map<String, Value>, AuditError> {
    let mut body = request(&start.context, Phase::Start)?;
    if let Some(pinned) = &start.pinned {
        body.insert("pinned".to_owned(), pinned_value(pinned));
    }
    if let Some(asked) = &start.asked {
        body.insert("asked".to_owned(), asked_value(asked, start.context.action));
    }
    if let Some(plan) = &start.plan {
        body.insert("plan".to_owned(), plan_value(plan));
    }
    Ok(body)
}

fn pinned_value(pinned: &Pinned) -> Value {
    json!({
        "model": pinned.model,
        "manifest_id": pinned.manifest_id,
        "reference_time": pinned.reference_time,
        "time_zone": pinned.time_zone,
    })
}

/// `asked` of a start record: the question; for a query that a discover function runs, the
/// `operationId` `action` of that function (DIS-1.7a); and for the collection of a stored result,
/// the identifier of its job (JOB-3.3).
fn asked_value(asked: &Asked, action: Option<&'static str>) -> Value {
    let form = match asked.form {
        Form::Query => "query",
        Form::Sql => "sql",
    };
    let mut value = json!({
        "metrics": asked.metrics,
        "dimensions": asked.dimensions,
        "filters": asked.filters.iter().map(filter_value).collect::<Vec<_>>(),
        "form": form,
    });
    if let (Some(action), Value::Object(members)) = (action, &mut value) {
        members.insert("action".to_owned(), json!(action));
    }
    if let (Some(job), Value::Object(members)) = (&asked.target, &mut value) {
        members.insert("target".to_owned(), json!(job));
    }
    value
}

/// One member of `asked.filters`: its fields, operator and `inlined` always, its values as the
/// request path masked them (AUD-4.2, AUD-4.11, AUD-4.12).
fn filter_value(filter: &AskedFilter) -> Value {
    json!({
        "fields": filter.fields,
        "operator": filter.operator,
        "values": filter.values.iter().map(FilterValue::to_json).collect::<Vec<_>>(),
        "inlined": filter.inlined,
    })
}

fn plan_value(plan: &Plan) -> Value {
    json!({
        "plan_hash": plan.plan_hash,
        "cache_key": plan.cache_key,
        "producer": plan.producer,
        "dialect": plan.dialect,
        "data_source": plan.data_source,
    })
}

fn request_end(end: &RequestEnd) -> Result<Map<String, Value>, AuditError> {
    let mut body = request(&end.context, Phase::End)?;
    if let Some(action) = end.context.action {
        body.insert("asked".to_owned(), json!({ "action": action }));
    }
    body.insert(
        "outcome".to_owned(),
        outcome(&end.status, end.result.as_ref()),
    );
    if !end.timings_ms.is_empty() {
        body.insert("timings_ms".to_owned(), json!(end.timings_ms));
    }
    if !end.warnings.is_empty() {
        body.insert("warnings".to_owned(), json!(end.warnings));
    }
    Ok(body)
}

/// `outcome`: the status, the code exactly when the status is not `ok`, who cancelled a
/// cancelled request, and what was delivered (AUD-3.5).
fn outcome(status: &Status, result: Option<&ResultSummary>) -> Value {
    let mut outcome = Map::new();
    let (text, code) = match status {
        Status::Ok => ("ok", None),
        Status::Error { code } => ("error", Some(code)),
        Status::Cancelled { code, by } => {
            let by = match by {
                CancelledBy::Client => "client",
                CancelledBy::Operator => "operator",
                CancelledBy::Limit => "limit",
            };
            outcome.insert("cancelled_by".to_owned(), json!(by));
            ("cancelled", Some(code))
        }
    };
    outcome.insert("status".to_owned(), json!(text));
    if let Some(code) = code {
        outcome.insert("code".to_owned(), json!(code));
    }
    if let Some(result) = result {
        outcome.insert("rows".to_owned(), json!(result.rows));
        outcome.insert("bytes".to_owned(), json!(result.bytes));
        outcome.insert("cache".to_owned(), json!(result.cache));
        outcome.insert(
            "result_fingerprint".to_owned(),
            json!(result.result_fingerprint),
        );
        outcome.insert("receipt_id".to_owned(), json!(result.receipt_id));
        outcome.insert(
            "shared_execution".to_owned(),
            json!(result.shared_execution),
        );
    }
    Value::Object(outcome)
}

/// The fields of an `admin` record of `phase`, without its outcome: who acted, and in `asked`
/// the action and its target, if any (AUD-3.5).
fn admin(action: &AdminAction, phase: Phase) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::Admin)?;
    insert(&mut body, "phase", &phase)?;
    if let Some(request_id) = &action.request_id {
        insert(&mut body, "request_id", &request_id.to_string())?;
    }
    if let Some(identity) = &action.identity {
        add_identity(&mut body, identity);
    }
    let mut asked = Map::new();
    asked.insert("action".to_owned(), json!(action.action));
    if let Some(target) = &action.target {
        asked.insert("target".to_owned(), json!(target));
    }
    if let Some(purge) = &action.purge {
        cache::add_range(&mut asked, &purge.range);
    }
    body.insert("asked".to_owned(), Value::Object(asked));
    Ok(body)
}

fn system(event: &SystemEvent) -> Result<Map<String, Value>, AuditError> {
    let action = match event.action {
        SystemAction::Shutdown => "shutdown",
        SystemAction::PublicationAdopted => "publication_adopted",
        SystemAction::PublicationRejected => "publication_rejected",
        SystemAction::ModelActivated => "model_activated",
        SystemAction::ModelWithdrawn => "model_withdrawn",
        SystemAction::WorkerLost => "worker_lost",
        SystemAction::RepeatMismatch => "repeat_mismatch",
        SystemAction::SealIssued => "seal_issued",
    };
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::System)?;
    body.insert("asked".to_owned(), json!({ "action": action }));
    body.insert("outcome".to_owned(), outcome(&event.status, None));
    Ok(body)
}

/// The fields of a `security` record: `asked.action` and its members, and the issuer of a token
/// whose scopes were reduced (AUD-2.1). It has no outcome: it is not the outcome of a request
/// (AUD-2.2).
fn security(event: &SecurityRecord) -> Result<Map<String, Value>, AuditError> {
    let mut body = Map::new();
    insert(&mut body, "kind", &AuditKind::Security)?;
    let asked = match event {
        SecurityRecord::Brake { origin } => json!({ "action": "brake", "origin": origin.as_str() }),
        SecurityRecord::ScopeAboveCeiling {
            issuer_id,
            scopes_dropped,
        } => {
            body.insert(
                "identity".to_owned(),
                json!({ "issuer_id": issuer_id.as_str() }),
            );
            let names: Vec<&str> = scopes_dropped.iter().copied().map(scope_name).collect();
            json!({ "action": "scope_above_ceiling", "scopes_dropped": names })
        }
        SecurityRecord::CacheEntryCorrupt => json!({ "action": "cache_entry_corrupt" }),
    };
    body.insert("asked".to_owned(), asked);
    Ok(body)
}

/// The name a dropped scope is recorded with: a scope of the service by its name, any other as
/// `<foreign>`, because its text is part of the token (IDN-1.7, IDN-6.3).
fn scope_name(scope: DroppedScope) -> &'static str {
    match scope {
        DroppedScope::Service(scope) => scope.name(),
        DroppedScope::Foreign => FOREIGN_SCOPE,
    }
}
