//! `GET /v1/openapi.json`: the API description in JSON, bundled and embedded at build time
//! (API-8.1), and the warning of API-3.8 in the documentation of the API.

#![cfg(test)]

mod common;

use accipiter_door_api::description::OPENAPI_JSON;
use accipiter_door_api::routes::ROUTES;
use axum::http::StatusCode;
use common::*;
use serde_json::Value;

/// Whether `value` holds a `$ref` to another file.
fn has_external_reference(value: &Value) -> bool {
    match value {
        Value::Object(members) => members.iter().any(|(name, member)| {
            (name == "$ref" && member.as_str().is_some_and(|text| !text.starts_with('#')))
                || has_external_reference(member)
        }),
        Value::Array(items) => items.iter().any(has_external_reference),
        _ => false,
    }
}

#[test]
fn api_8_1_the_description_is_served_with_a_valid_token() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get(
        "/v1/openapi.json",
        &[("authorization", &bearer(NO_SCOPE_TOKEN))],
    );
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(
        reply.body, OPENAPI_JSON,
        "the same build serves the same bytes"
    );
    let refused = door.get("/v1/openapi.json", &[]);
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn api_8_1_the_description_is_bundled_in_one_document() {
    let description: Value = serde_json::from_slice(OPENAPI_JSON).unwrap();
    assert_eq!(description["openapi"], "3.1.0");
    assert!(!has_external_reference(&description));
    let paths = description["paths"].as_object().unwrap();
    let operations: usize = paths
        .values()
        .map(|path| path.as_object().unwrap().len())
        .sum();
    assert_eq!(operations, ROUTES.len());
    let query = &paths["/v1/query"]["post"];
    assert_eq!(query["operationId"], "query");
    assert_eq!(
        query["requestBody"]["content"]["application/json"]["schema"]["$id"],
        "https://accipiter.example/contracts/request/1.0.0"
    );
    let status = &paths["/v1/requests/{id}"]["delete"]["parameters"][0];
    assert_eq!(status["name"], "id", "an alias reads as its anchor");
}

#[test]
fn api_3_8_the_documentation_of_the_api_states_the_end_marker_rule() {
    let description: Value = serde_json::from_slice(OPENAPI_JSON).unwrap();
    let text = description["info"]["description"].as_str().unwrap();
    assert!(text.contains("an Arrow stream without its end-of-stream marker is invalid (API-3.8)"));
    let crate_documentation = include_str!("../src/lib.rs");
    assert!(crate_documentation.contains(
        "**An Arrow stream without its end-of-stream marker MUST be treated as invalid (API-3.8).**"
    ));
}
