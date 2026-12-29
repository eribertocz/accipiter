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
use accipiter_functions::RequestBody;
use accipiter_http::responses::{document_response, json_response, problem_of};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::route::Route;
use crate::served::ServedFunction;

/// The largest model document, in bytes of its UTF-8 form once its JSON string is decoded:
/// 10 MiB **[Default]** (ADM-3.1a).
const MAXIMUM_MODEL_BYTES: usize = 10 * 1024 * 1024;

/// The largest body of a registration the door reads, in bytes: twice the model limit, for the
/// JSON escapes, plus 1 MiB, 21 MiB in all (ADM-3.1a).
pub(crate) const MAXIMUM_REGISTRATION_BODY: usize = 2 * MAXIMUM_MODEL_BYTES + 1024 * 1024;

/// Why a body is not a registration.
#[derive(Debug, PartialEq, Eq)]
enum NotRegistration {
    /// The body passed [`MAXIMUM_REGISTRATION_BODY`], or its decoded model passed
    /// [`MAXIMUM_MODEL_BYTES`] (ADM-3.1a).
    TooLarge,
    /// The body is not the object of ADM-3.1.
    Invalid,
}

impl NotRegistration {
    /// The code the door answers.
    const fn code(&self) -> ErrorCode {
        match self {
            Self::TooLarge => ErrorCode::RecRequestTooLarge,
            Self::Invalid => ErrorCode::AdmModelRequestInvalid,
        }
    }
}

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
        ServedFunction::RegisterModel => match registration(body) {
            Ok(operation) => operation,
            Err(refused) => {
                let code = refused.code();
                path.record_admin_rejected(received, Some(identity), code)
                    .await;
                return problem_of(code, received.request_id, Map::new());
            }
        },
        ServedFunction::ProposeModel => ModelOperation::Propose,
        ServedFunction::ApproveModel => ModelOperation::Approve,
        ServedFunction::ActivateModel => ModelOperation::Activate,
        _ => ModelOperation::List,
    };
    match path.administer(received, identity, operation).await {
        Ok(AdminAnswer::Models(entries)) => {
            let models: Vec<Value> = entries.iter().map(entry_value).collect();
            json_response(StatusCode::OK, &json!({ "models": models }))
        }
        Ok(AdminAnswer::Created(entry)) => json_response(StatusCode::CREATED, &entry_value(&entry)),
        Ok(AdminAnswer::Entry(entry)) => json_response(StatusCode::OK, &entry_value(&entry)),
        Err(document) => document_response(&document),
    }
}

/// The registration a body asks: `{"model": <string>, "label": <optional string>}` and no
/// other member (ADM-3.1), the model of at most 10 MiB in UTF-8 bytes once decoded (ADM-3.1a).
fn registration(body: RequestBody<'_>) -> Result<ModelOperation, NotRegistration> {
    let RequestBody::Read(bytes) = body else {
        return Err(NotRegistration::TooLarge);
    };
    let Ok(Value::Object(mut members)) = serde_json::from_slice(bytes) else {
        return Err(NotRegistration::Invalid);
    };
    let Some(Value::String(model)) = members.remove("model") else {
        return Err(NotRegistration::Invalid);
    };
    let label = match members.remove("label") {
        None => None,
        Some(Value::String(label)) => Some(label),
        Some(_) => return Err(NotRegistration::Invalid),
    };
    if !members.is_empty() {
        return Err(NotRegistration::Invalid);
    }
    if model.len() > MAXIMUM_MODEL_BYTES {
        return Err(NotRegistration::TooLarge);
    }
    Ok(ModelOperation::Register { model, label })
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

#[cfg(test)]
mod tests {
    use std::pin::Pin;

    use accipiter_http::body::{ReadBody, read_body};
    use axum::body::{Body, HttpBody};

    use super::*;

    #[test]
    fn aud_3_5a_the_target_is_the_value_of_the_path_parameter() {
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
            Ok(ModelOperation::Register {
                model: "m".to_owned(),
                label: Some("r4".to_owned())
            })
        );
        assert_eq!(
            read(r#"{"model": "m"}"#),
            Ok(ModelOperation::Register {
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
            assert_eq!(read(body), Err(NotRegistration::Invalid), "{body}");
        }
    }

    #[test]
    fn adm_3_1a_the_body_limit_is_twice_the_model_limit_plus_one_mebibyte() {
        assert_eq!(MAXIMUM_REGISTRATION_BODY, 21 * 1024 * 1024);
        assert_eq!(
            registration(RequestBody::TooLarge),
            Err(NotRegistration::TooLarge)
        );
        assert_eq!(
            NotRegistration::TooLarge.code(),
            ErrorCode::RecRequestTooLarge
        );
    }

    #[test]
    fn adm_3_1a_row_14_the_model_is_counted_in_decoded_utf_8_bytes() {
        let model = "\u{e9}".repeat(5 * 1024 * 1024 + 1);
        assert!(model.chars().count() < MAXIMUM_MODEL_BYTES);
        let body = serde_json::to_vec(&json!({ "model": model })).unwrap();
        assert_eq!(
            registration(RequestBody::Read(&body)),
            Err(NotRegistration::TooLarge)
        );
    }

    #[test]
    fn adm_3_1a_row_15_a_model_of_exactly_ten_mebibytes_in_escapes_fits() {
        let model = "\"".repeat(MAXIMUM_MODEL_BYTES);
        let body = serde_json::to_vec(&json!({ "model": model })).unwrap();
        assert!(body.len() > 2 * MAXIMUM_MODEL_BYTES);
        assert!(body.len() <= MAXIMUM_REGISTRATION_BODY);
        assert!(matches!(
            registration(RequestBody::Read(&body)),
            Ok(ModelOperation::Register { .. })
        ));
    }
    /// A body of `remaining` chunks of one mebibyte that counts the chunks read from it.
    struct Chunks {
        remaining: usize,
        read: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl HttpBody for Chunks {
        type Data = axum::body::Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
            if self.remaining == 0 {
                return std::task::Poll::Ready(None);
            }
            self.remaining -= 1;
            self.read.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let chunk = axum::body::Bytes::from(vec![b'm'; 1024 * 1024]);
            std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(chunk))))
        }
    }

    #[test]
    fn adm_3_1a_row_16_a_registration_body_is_not_read_past_twenty_one_mebibytes() {
        let read = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let body = Body::new(Chunks {
            remaining: 22 * 4,
            read: std::sync::Arc::clone(&read),
        });
        let limit = MAXIMUM_REGISTRATION_BODY;
        let outcome = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(read_body(body, limit))
            .unwrap();
        assert!(matches!(outcome, ReadBody::TooLarge));
        assert_eq!(read.load(std::sync::atomic::Ordering::SeqCst), 22);
    }
}
