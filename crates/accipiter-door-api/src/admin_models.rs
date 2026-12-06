//! The administration routes of the model registry: `GET /v1/admin/models`,
//! `POST /v1/admin/models`, and `POST /v1/admin/models/{version}/propose`, `/approve` and
//! `/activate` (ADM-1.1, ADM-3.1, ADM-3.3, ADM-3.4).
//!
//! The door reads the request and writes the entries as JSON; the core records the action and
//! calls the registry (ADM-1.2).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::interfaces::{Activation, Administrator, ModelEntry};
use accipiter_core::{
    AdminAnswer, AdminReceived, Identity, ModelOperation, QueryPath, UtcTimestamp,
};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::protected::RequestBody;
use crate::responses::{document_response, internal, problem_of, with_body};
use crate::route::Route;
use crate::served::ServedFunction;

/// The media type of every answer.
const JSON: &str = "application/json";

/// The largest model document, in characters: 10 MiB **[Default]** (ADM-3.1).
const MAXIMUM_MODEL_CHARACTERS: usize = 10 * 1024 * 1024;

/// The largest body of a registration the door reads, in bytes: a model of the largest size
/// whose every character is written as a six-byte JSON escape, and room for the label.
pub(crate) const MAXIMUM_REGISTRATION_BODY: usize = 6 * MAXIMUM_MODEL_CHARACTERS + 64 * 1024;

/// The administration request to `route` at `path`, received as `request_id`: its action is the
/// `operationId` of the route and its target the value of its path parameter (AUD-3.5).
pub(crate) fn received(
    route: Route,
    path: &str,
    request_id: accipiter_core::RequestId,
) -> AdminReceived {
    AdminReceived {
        request_id,
        action: route.operation(),
        target: path_parameter(route.path().as_str(), path),
    }
}

/// The value of the first parameter of `template` in `path`, if the template has one.
fn path_parameter(template: &str, path: &str) -> Option<String> {
    template
        .split('/')
        .zip(path.split('/'))
        .find(|(segment, _)| segment.starts_with('{'))
        .map(|(_, value)| value.to_owned())
}

/// The answer of the administration function `function` of the model registry, for `identity`,
/// who holds `accipiter:admin`.
pub(crate) async fn answer(
    path: &QueryPath,
    received: &AdminReceived,
    identity: &Identity,
    function: ServedFunction,
    body: RequestBody<'_>,
) -> Response {
    let operation = match function {
        ServedFunction::RegisterModel => {
            let Some(operation) = registration(body) else {
                let code = ErrorCode::AdmModelRequestInvalid;
                path.record_admin_rejected(received, Some(identity), code)
                    .await;
                return problem_of(code, received.request_id, Map::new());
            };
            operation
        }
        ServedFunction::ProposeModel => ModelOperation::Propose,
        ServedFunction::ApproveModel => ModelOperation::Approve,
        ServedFunction::ActivateModel => ModelOperation::Activate,
        _ => ModelOperation::List,
    };
    match path.administer(received, identity, operation).await {
        Ok(AdminAnswer::Models(entries)) => {
            let models: Vec<Value> = entries.iter().map(entry_value).collect();
            respond(StatusCode::OK, &json!({ "models": models }))
        }
        Ok(AdminAnswer::Created(entry)) => respond(StatusCode::CREATED, &entry_value(&entry)),
        Ok(AdminAnswer::Entry(entry)) => respond(StatusCode::OK, &entry_value(&entry)),
        Err(document) => document_response(&document),
    }
}

/// The registration a body asks: `{"model": <string>, "label": <optional string>}`, the model
/// of at most 10 MiB, and no other member (ADM-3.1); `None` for any other body.
fn registration(body: RequestBody<'_>) -> Option<ModelOperation> {
    let RequestBody::Read(bytes) = body else {
        return None;
    };
    let Value::Object(mut members) = serde_json::from_slice(bytes).ok()? else {
        return None;
    };
    let Some(Value::String(model)) = members.remove("model") else {
        return None;
    };
    let label = match members.remove("label") {
        None => None,
        Some(Value::String(label)) => Some(label),
        Some(_) => return None,
    };
    let fits = model.chars().count() <= MAXIMUM_MODEL_CHARACTERS;
    (members.is_empty() && fits).then_some(ModelOperation::Register { model, label })
}

/// The entry of a version as ADM-3.3 writes it.
fn entry_value(entry: &ModelEntry) -> Value {
    let activations: Vec<Value> = entry.activations.iter().map(activation_value).collect();
    json!({
        "version": entry.version.as_str(),
        "label": entry.label,
        "registered_at": entry.registered_at.rfc3339_microseconds(),
        "registered_by": entry.registered_by.menura_subject(),
        "status": entry.status.as_str(),
        "proposed_by": entry.proposed_by.as_ref().map(Administrator::menura_subject),
        "approved_by": entry.approved_by.as_ref().map(Administrator::menura_subject),
        "activations": activations,
    })
}

/// One activation of a version (ADM-3.3).
fn activation_value(activation: &Activation) -> Value {
    json!({
        "activated_at": activation.activated_at.rfc3339_microseconds(),
        "activated_by": activation.activated_by.menura_subject(),
        "deactivated_at": activation.deactivated_at.map(UtcTimestamp::rfc3339_microseconds),
    })
}

/// The response `code` with the JSON body `content`.
fn respond(code: StatusCode, content: &Value) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(code, JSON, bytes),
        Err(_) => internal(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_3_5_the_target_is_the_value_of_the_path_parameter() {
        let template = "/v1/admin/models/{version}/activate";
        assert_eq!(
            path_parameter(template, "/v1/admin/models/abc/activate").as_deref(),
            Some("abc")
        );
        assert_eq!(path_parameter("/v1/admin/models", "/v1/admin/models"), None);
    }

    #[test]
    fn adm_3_1_a_registration_is_a_model_and_an_optional_label() {
        let read = |text: &'static str| registration(RequestBody::Read(text.as_bytes()));
        assert_eq!(
            read(r#"{"model": "m", "label": "r4"}"#),
            Some(ModelOperation::Register {
                model: "m".to_owned(),
                label: Some("r4".to_owned())
            })
        );
        assert_eq!(
            read(r#"{"model": "m"}"#),
            Some(ModelOperation::Register {
                model: "m".to_owned(),
                label: None
            })
        );
        for body in [
            "",
            "[]",
            "{}",
            r#"{"model": 1}"#,
            r#"{"model": "m", "label": 2}"#,
            r#"{"model": "m", "location": "/etc"}"#,
            r#"{"label": "r4"}"#,
        ] {
            assert_eq!(read(body), None, "{body}");
        }
        assert_eq!(registration(RequestBody::TooLarge), None);
    }

    #[test]
    fn adm_3_1_a_model_above_ten_mebibytes_is_not_a_registration() {
        let model = "m".repeat(MAXIMUM_MODEL_CHARACTERS + 1);
        let body = serde_json::to_vec(&json!({ "model": model })).unwrap();
        assert_eq!(registration(RequestBody::Read(&body)), None);
    }
}
