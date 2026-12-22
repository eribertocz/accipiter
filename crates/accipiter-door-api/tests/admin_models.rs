//! The administration routes of the model registry over HTTP, with a test registry and a test
//! audit log behind the core (ADM-1.1, ADM-1.2, ADM-3, AUD-2.2, AUD-3.5).

#![cfg(test)]

mod common;

use accipiter_core::interfaces::{AdminAction, AuditEvent, Status};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

/// The five routes of 0.3.0, with a version that is not registered.
const ROUTES: [(&str, &str, &str); 5] = [
    ("GET", "/v1/admin/models", "adminListModels"),
    ("POST", "/v1/admin/models", "adminRegisterModel"),
    ("POST", "/v1/admin/models/{v}/propose", "adminProposeModel"),
    ("POST", "/v1/admin/models/{v}/approve", "adminApproveModel"),
    (
        "POST",
        "/v1/admin/models/{v}/activate",
        "adminActivateModel",
    ),
];

fn version() -> String {
    version_of(b"model one").as_str().to_owned()
}

fn call(door: &Harness, method: &str, path: &str, token: &str, body: &str) -> Reply {
    let authorization = bearer(token);
    let mut headers = vec![("authorization", authorization.as_str())];
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    door.send(request(method, path, &headers, body))
}

fn register(door: &Harness, token: &str) -> Reply {
    let body = r#"{"model": "model one", "label": "release 4"}"#;
    call(door, "POST", "/v1/admin/models", token, body)
}

fn on_version(door: &Harness, action: &str, token: &str) -> Reply {
    let path = format!("/v1/admin/models/{}/{action}", version());
    call(door, "POST", &path, token, "")
}

fn body(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap()
}

/// The `admin` records: their action, their target, their phase and, for an end record, its
/// status.
fn records(door: &Harness) -> Vec<(String, Option<String>, Option<Status>)> {
    door.data
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::AdminStart(AdminAction { action, target, .. }) => {
                Some((action, target, None))
            }
            AuditEvent::AdminEnd { action, status } => {
                Some((action.action, action.target, Some(status)))
            }
            _ => None,
        })
        .collect()
}

fn error(code: &'static str) -> Status {
    Status::Error { code: code.into() }
}

#[test]
fn adm_1_1_every_model_route_requires_the_admin_scope() {
    let door = Harness::start(Mode::Direct);
    for (method, template, operation) in ROUTES {
        let path = template.replace("{v}", &version());
        let reply = call(&door, method, &path, QUERY_TOKEN, "");
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{operation}");
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
        let challenge = reply.header("www-authenticate").unwrap();
        assert!(
            challenge.contains("scope=\"accipiter:admin\""),
            "{challenge}"
        );
    }
    let recorded = records(&door);
    assert_eq!(recorded.len(), ROUTES.len());
    for ((_, template, operation), (action, target, status)) in ROUTES.iter().zip(recorded) {
        assert_eq!(action, *operation);
        assert_eq!(target.is_some(), template.contains("{v}"));
        assert_eq!(status, Some(error("ACC_IDN_SCOPE_INSUFFICIENT")));
    }
}

#[test]
fn adm_3_4_a_model_is_registered_proposed_approved_and_activated() {
    let door = Harness::start(Mode::Direct);
    let created = register(&door, ADMIN_TOKEN);
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.header("content-type"), Some("application/json"));
    assert_eq!(
        body(&created),
        json!({
            "version": version(),
            "label": "release 4",
            "registered_at": "1970-01-01T00:00:00.000000Z",
            "registered_by": "company:alice",
            "status": "registered",
            "proposed_by": null,
            "approved_by": null,
            "activations": [],
        })
    );
    assert_eq!(register(&door, ADMIN_TOKEN).status, StatusCode::OK);
    assert_eq!(
        on_version(&door, "propose", ADMIN_TOKEN).status,
        StatusCode::OK
    );
    let approved = on_version(&door, "approve", OTHER_ADMIN_TOKEN);
    assert_eq!(approved.status, StatusCode::OK);
    assert_eq!(body(&approved)["approved_by"], "company:bob");
    let activated = on_version(&door, "activate", ADMIN_TOKEN);
    assert_eq!(activated.status, StatusCode::OK);
    assert_eq!(body(&activated)["status"], "active");
    assert_eq!(
        body(&activated)["activations"],
        json!([{
            "activated_at": "1970-01-01T00:00:00.000001Z",
            "activated_by": "company:alice",
            "deactivated_at": null,
        }])
    );
    let listed = call(&door, "GET", "/v1/admin/models", ADMIN_TOKEN, "");
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(body(&listed)["models"], json!([body(&activated)]));
}

#[test]
fn adm_1_2_an_action_has_a_start_record_and_an_end_record_with_its_outcome() {
    let door = Harness::start(Mode::Direct);
    register(&door, ADMIN_TOKEN);
    on_version(&door, "propose", ADMIN_TOKEN);
    let refused = on_version(&door, "approve", ADMIN_TOKEN);
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.code(), "ACC_ADM_SECOND_APPROVER_REQUIRED");
    let target = Some(version());
    assert_eq!(
        records(&door),
        vec![
            ("adminRegisterModel".to_owned(), None, None),
            ("adminRegisterModel".to_owned(), None, Some(Status::Ok)),
            ("adminProposeModel".to_owned(), target.clone(), None),
            (
                "adminProposeModel".to_owned(),
                target.clone(),
                Some(Status::Ok)
            ),
            ("adminApproveModel".to_owned(), target.clone(), None),
            (
                "adminApproveModel".to_owned(),
                target,
                Some(error("ACC_ADM_SECOND_APPROVER_REQUIRED"))
            ),
        ]
    );
}

#[test]
fn aud_2_2_a_rejected_admin_request_has_only_its_end_record() {
    let door = Harness::start(Mode::Direct);
    let reply = call(&door, "GET", "/v1/admin/models", "forged", "");
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    let invalid = call(
        &door,
        "POST",
        "/v1/admin/models",
        ADMIN_TOKEN,
        r#"{"location": "/etc/model.yaml"}"#,
    );
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.code(), "ACC_ADM_MODEL_REQUEST_INVALID");
    assert_eq!(
        records(&door),
        vec![
            (
                "adminListModels".to_owned(),
                None,
                Some(error("ACC_IDN_TOKEN_MALFORMED"))
            ),
            (
                "adminRegisterModel".to_owned(),
                None,
                Some(error("ACC_ADM_MODEL_REQUEST_INVALID"))
            ),
        ]
    );
    assert!(door.data.registry.entries.lock().unwrap().is_empty());
}

#[test]
fn adm_3_4_a_version_that_is_not_registered_is_not_found() {
    let door = Harness::start(Mode::Direct);
    for path in [
        format!("/v1/admin/models/{}/activate", version()),
        "/v1/admin/models/release-4/propose".to_owned(),
    ] {
        let reply = call(&door, "POST", &path, ADMIN_TOKEN, "");
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.code(), "ACC_ADM_MODEL_NOT_FOUND");
    }
}

#[test]
fn adm_3_1_an_invalid_model_answers_the_diagnostics_of_menura() {
    let door = Harness::start(Mode::Direct);
    let model = std::str::from_utf8(INVALID_MODEL).unwrap();
    let body = json!({ "model": model }).to_string();
    let reply = call(&door, "POST", "/v1/admin/models", ADMIN_TOKEN, &body);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_ADM_MODEL_INVALID");
    assert_eq!(
        problem["diagnostics"],
        json!([{ "code": "E0-READ-01", "message": "The model is not valid YAML." }])
    );
    assert!(door.data.registry.entries.lock().unwrap().is_empty());
}

/// One mebibyte.
const MIB: usize = 1024 * 1024;

#[test]
fn adm_3_1a_row_14_a_model_of_more_than_ten_mebibytes_in_utf_8_is_too_large() {
    let door = Harness::start(Mode::Direct);
    let model = "\u{e9}".repeat(5 * MIB + 1);
    assert!(model.chars().count() < 10 * MIB);
    let body = json!({ "model": model }).to_string();
    let reply = call(&door, "POST", "/v1/admin/models", ADMIN_TOKEN, &body);
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
    assert!(door.data.registry.entries.lock().unwrap().is_empty());
    assert_eq!(
        records(&door),
        vec![(
            "adminRegisterModel".to_owned(),
            None,
            Some(error("ACC_REC_REQUEST_TOO_LARGE"))
        )]
    );
}

#[test]
fn adm_3_1a_row_15_a_model_of_ten_mebibytes_in_a_body_of_twenty_is_validated() {
    let door = Harness::start(Mode::Direct);
    let model = "\"".repeat(10 * MIB);
    let body = json!({ "model": model }).to_string();
    assert!(body.len() > 20 * MIB);
    let reply = call(&door, "POST", "/v1/admin/models", ADMIN_TOKEN, &body);
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(door.data.registry.entries.lock().unwrap().len(), 1);
}

#[test]
fn adm_3_1a_row_16_a_body_of_twenty_two_mebibytes_is_too_large() {
    let door = Harness::start(Mode::Direct);
    let body = format!(r#"{{"model": "{}"}}"#, "m".repeat(22 * MIB));
    let reply = call(&door, "POST", "/v1/admin/models", ADMIN_TOKEN, &body);
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
    assert!(door.data.registry.entries.lock().unwrap().is_empty());
}
