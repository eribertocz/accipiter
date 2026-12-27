//! The functions that require no token (IDN-1.1): the protected resource metadata, the health
//! checks and the receipt keys (RCP-4.3).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{QueryPath, RequestId};
use accipiter_http::ResourceMetadata;
use accipiter_http::form::has_unknown_field;
use accipiter_http::responses::{bare, bare_error, internal, problem_of, with_body};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Map;

use crate::later::not_yet_available;
use crate::route::{Method, Route, Version};
use accipiter_http::media::is_acceptable;

/// A function of IDN-1.1, which requires no token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFunction {
    /// `GET /.well-known/oauth-protected-resource` (IDN-11.1).
    Metadata,
    /// `GET /.well-known/accipiter-receipt-keys`.
    ReceiptKeys,
    /// `GET /healthz` (API-9.1).
    Liveness,
    /// `GET /readyz` (API-9.2).
    Readiness,
}

impl OpenFunction {
    /// The function of `route`, if it requires no token.
    pub(crate) fn of(route: Route) -> Option<Self> {
        if route.method() != Method::Get {
            return None;
        }
        match route.path().as_str() {
            "/.well-known/oauth-protected-resource" => Some(Self::Metadata),
            "/.well-known/accipiter-receipt-keys" => Some(Self::ReceiptKeys),
            "/healthz" => Some(Self::Liveness),
            "/readyz" => Some(Self::Readiness),
            _ => None,
        }
    }
}

/// What one request to an open function carries.
pub(crate) struct OpenRequest<'a> {
    pub(crate) route: Route,
    pub(crate) headers: &'a HeaderMap,
    pub(crate) query: Option<&'a str>,
    pub(crate) body: &'a [u8],
    pub(crate) request_id: RequestId,
    /// The core, which knows whether the replica can serve requests (API-9.2) and builds the
    /// document of the receipt keys (RCP-4.3).
    pub(crate) core: &'a QueryPath,
}

/// The answer of `function`, without reading any token.
///
/// The health checks answer only a status code (API-9.3): 400 for an unknown query parameter
/// (API-2.5), 415 for a body that is not JSON (API-2.8), and otherwise 200; except `/readyz`,
/// which answers 503 when the last background check found a dependency unavailable (API-9.2).
/// The other functions answer their document, or the problem document of the failure.
pub(crate) async fn answer(
    function: OpenFunction,
    request: &OpenRequest<'_>,
    metadata: &ResourceMetadata,
    running: Version,
) -> Response {
    let media_ok = is_acceptable(request.headers, request.body);
    let query_ok = !has_unknown_field(request.query, request.route.query_parameters());
    if matches!(function, OpenFunction::Liveness | OpenFunction::Readiness) {
        return match (media_ok, query_ok) {
            (false, _) => bare_error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                ErrorCode::ApiUnsupportedMediaType.class(),
            ),
            (true, false) => bare_error(
                StatusCode::BAD_REQUEST,
                ErrorCode::ApiUnknownParameter.class(),
            ),
            (true, true) if function == OpenFunction::Readiness && !request.core.is_ready() => {
                bare(StatusCode::SERVICE_UNAVAILABLE)
            }
            (true, true) => bare(StatusCode::OK),
        };
    }
    if !media_ok {
        return problem_of(
            ErrorCode::ApiUnsupportedMediaType,
            request.request_id,
            Map::new(),
        );
    }
    if !query_ok {
        return problem_of(
            ErrorCode::ApiUnknownParameter,
            request.request_id,
            Map::new(),
        );
    }
    if crate::later::is_later(request.route, running) {
        return not_yet_available(request.route, running, request.request_id);
    }
    match function {
        OpenFunction::Metadata => with_body(
            StatusCode::OK,
            "application/json",
            metadata.document().to_vec(),
        ),
        OpenFunction::ReceiptKeys => receipt_keys(request).await,
        OpenFunction::Liveness | OpenFunction::Readiness => internal(),
    }
}

/// The JWKS document of the receipt keys, without reading any token (RCP-4.3, IDN-1.1); when it
/// cannot be built, the problem document of its code.
async fn receipt_keys(request: &OpenRequest<'_>) -> Response {
    match request.core.receipt_keys().await {
        Ok(document) => with_body(StatusCode::OK, "application/json", document.into_bytes()),
        Err(failure) => problem_of(failure.code(), request.request_id, Map::new()),
    }
}
