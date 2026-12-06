//! `GET /v1/openapi.json`: the API description, converted to JSON with every `$ref` resolved
//! within one document at build time and embedded in the binary, so that the same build serves
//! the same bytes (API-8.1, TEC-5.2).

use axum::http::StatusCode;
use axum::response::Response;

use crate::accept::JSON;
use crate::responses::with_body;

/// The bundled description, written by the build script of this crate.
pub const OPENAPI_JSON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/openapi.json"));

/// The description, with status 200.
pub(crate) fn answer() -> Response {
    with_body(StatusCode::OK, JSON, OPENAPI_JSON.to_vec())
}
