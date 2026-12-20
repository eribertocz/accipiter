//! ERR-3.1 and ERR-3.5: the RFC 9457 form of an error document in the API door.

#![cfg(test)]

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::{ErrorClass, ErrorDocument};
use accipiter_contracts::failure::{AccipiterError, unexpected_failure};
use accipiter_door_api::problem::{PROBLEM_MEDIA_TYPE, code_status, problem, status_of};
use serde_json::Value;

const REQUEST_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

fn request_id() -> RequestId {
    RequestId::parse(REQUEST_ID).unwrap()
}

fn document(code: ErrorCode) -> ErrorDocument {
    AccipiterError::new(code, request_id())
        .with_retry_after_seconds(30)
        .document()
        .unwrap()
}

fn body(document: &ErrorDocument) -> (u16, Value) {
    let rendered = problem(document).unwrap();
    assert_eq!(rendered.media_type, "application/problem+json");
    assert_eq!(rendered.media_type, PROBLEM_MEDIA_TYPE);
    (
        rendered.status,
        serde_json::from_slice(&rendered.body).unwrap(),
    )
}

#[test]
fn err_3_1_the_problem_has_type_title_and_status() {
    for code in ErrorCode::ALL {
        let document = document(*code);
        let (status, value) = body(&document);
        assert_eq!(
            value["type"],
            format!("urn:accipiter:error:{}", code.text())
        );
        assert_eq!(value["title"], code.message());
        assert_eq!(value["status"], status);
        assert_eq!(
            status,
            code_status(*code).unwrap_or(status_of(code.class()))
        );
    }
}

/// The status in parentheses that the registry gives a code, such as 415 in
/// "`invalid_request` (415)".
fn registry_status(code: ErrorCode) -> Option<u16> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/reference/error-codes.md"
    );
    let registry = std::fs::read_to_string(path).unwrap();
    let prefix = format!("| `{}` |", code.text());
    let row = registry.lines().find(|line| line.starts_with(&prefix))?;
    let class = row.get(prefix.len()..)?.split('|').next()?;
    let (_, after) = class.split_once("` (")?;
    after.get(..3)?.parse().ok()
}

#[test]
fn err_3_1_a_status_the_code_table_gives_replaces_the_class_status() {
    for code in ErrorCode::ALL {
        assert_eq!(
            code_status(*code),
            registry_status(*code),
            "{}",
            code.text()
        );
    }
    let (status, value) = body(&document(ErrorCode::ApiUnsupportedMediaType));
    assert_eq!((status, value["status"].as_u64()), (415, Some(415)));
    assert_eq!(value["class"], "invalid_request");
    let (status, value) = body(&document(ErrorCode::ApiMethodNotAllowed));
    assert_eq!((status, value["status"].as_u64()), (405, Some(405)));
    assert_eq!(value["class"], "invalid_request");
}

#[test]
fn err_3_1_a_menura_code_takes_the_status_of_its_class() {
    let mut document = document(ErrorCode::ApiUnsupportedMediaType);
    document.source = accipiter_contracts::documents::error::ErrorSource::Menura;
    let (status, _) = body(&document);
    assert_eq!(status, 400);
}

#[test]
fn err_3_1_the_fields_of_the_document_are_extension_members() {
    let document = AccipiterError::new(ErrorCode::IdnTooManyFailures, request_id())
        .with_location("/query".to_owned())
        .with_retry_after_seconds(60)
        .document()
        .unwrap();
    let (_, value) = body(&document);
    let mut members = value.as_object().unwrap().clone();
    for name in ["type", "title", "status"] {
        members.remove(name);
    }
    assert_eq!(
        Value::Object(members),
        serde_json::to_value(&document).unwrap()
    );
    assert_eq!(value["request_id"], REQUEST_ID);
    assert_eq!(value["retry_after_seconds"], 60);
    assert_eq!(value["location"], "/query");
}

#[test]
fn err_3_1_the_body_is_byte_identical_for_the_same_document() {
    let document = unexpected_failure(&(), request_id());
    let first = problem(&document).unwrap();
    assert_eq!(first, problem(&document).unwrap());
    assert_eq!(first.status, 500);
    let text = String::from_utf8(first.body).unwrap();
    assert!(
        text.starts_with(r#"{"class":"internal","code":"ACC_INTERNAL","#),
        "{text}"
    );
}

#[test]
fn err_3_1_every_class_has_the_status_of_the_table() {
    let table = [
        (ErrorClass::InvalidRequest, 400),
        (ErrorClass::Unauthenticated, 401),
        (ErrorClass::Forbidden, 403),
        (ErrorClass::NotFound, 404),
        (ErrorClass::Conflict, 409),
        (ErrorClass::Gone, 410),
        (ErrorClass::TooLarge, 413),
        (ErrorClass::InvalidQuery, 422),
        (ErrorClass::ResultLimit, 422),
        (ErrorClass::RateLimited, 429),
        (ErrorClass::Cancelled, 409),
        (ErrorClass::Timeout, 504),
        (ErrorClass::Unavailable, 503),
        (ErrorClass::NotImplemented, 501),
        (ErrorClass::Internal, 500),
    ];
    for (class, status) in table {
        assert_eq!(status_of(class), status, "{class:?}");
    }
}

#[test]
fn err_3_5_token_invalid_is_unauthenticated_with_401() {
    assert_eq!(
        ErrorCode::IdnTokenInvalid.class(),
        ErrorClass::Unauthenticated
    );
    let (status, value) = body(&document(ErrorCode::IdnTokenInvalid));
    assert_eq!(status, 401);
    assert_eq!(value["class"], "unauthenticated");
}

#[test]
fn err_3_5_too_many_failures_is_rate_limited_with_429() {
    assert_eq!(
        ErrorCode::IdnTooManyFailures.class(),
        ErrorClass::RateLimited
    );
    let (status, value) = body(&document(ErrorCode::IdnTooManyFailures));
    assert_eq!(status, 429);
    assert_eq!(value["class"], "rate_limited");
}
