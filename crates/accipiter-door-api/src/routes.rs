//! The route table of the API door: every route the API offers, in the order of the API
//! description (API-8.2, TEC-5.2).
//!
//! The table is checked against `spec/doors/api/openapi.yaml` by `just openapi`: every route is an
//! operation of the description and the reverse, and the version of each route equals its
//! `x-accipiter-since`.

use crate::route::{Method, PathTemplate, Route, Version};

/// Every route of the API, with the first version that offers it.
pub const ROUTES: &[Route] = &[
    route(Method::Post, "/v1/query", 0, 3, 0),
    route(Method::Post, "/v1/query/check", 0, 11, 0),
    route(Method::Post, "/v1/batch", 0, 11, 0),
    route(Method::Get, "/v1/requests/{id}", 0, 3, 0),
    route(Method::Delete, "/v1/requests/{id}", 0, 3, 0),
    route(Method::Get, "/v1/requests/{id}/result", 0, 11, 0),
    route(Method::Post, "/v1/sessions", 0, 4, 0),
    route(Method::Get, "/v1/sessions/current", 0, 4, 0),
    route(Method::Delete, "/v1/sessions/current", 0, 4, 0),
    route(Method::Get, "/v1/sessions/current/news", 0, 4, 0),
    route(Method::Post, "/v1/sessions/current/renew", 0, 4, 0),
    route(Method::Get, "/v1/sessions/current/summary", 0, 6, 0),
    route(Method::Get, "/v1/receipts/{id}", 0, 3, 0),
    route(Method::Post, "/v1/receipts/verify", 0, 6, 0),
    route(Method::Post, "/v1/receipts/compare", 0, 6, 0),
    route(Method::Get, "/v1/receipts/{id}/full", 0, 6, 0),
    route(Method::Get, "/v1/receipts/{id}/technical", 0, 6, 0),
    route(Method::Get, "/v1/catalog", 0, 8, 0),
    route(Method::Post, "/v1/catalog/element", 0, 8, 0),
    route(Method::Post, "/v1/catalog/search", 0, 8, 0),
    route(Method::Post, "/v1/catalog/combinable", 0, 8, 0),
    route(Method::Get, "/v1/catalog/changes", 0, 8, 0),
    route(Method::Post, "/v1/values", 0, 8, 0),
    route(Method::Post, "/v1/values/search", 0, 8, 0),
    route(Method::Get, "/v1/freshness", 0, 8, 0),
    route(Method::Get, "/v1/capabilities", 0, 8, 0),
    route(Method::Post, "/v1/explain", 0, 8, 0),
    route(Method::Get, "/v1/audit/mine", 0, 5, 0),
    route(Method::Post, "/v1/audit/search", 0, 5, 0),
    route(Method::Post, "/v1/audit/verify", 0, 5, 0),
    route(Method::Get, "/v1/usage", 0, 5, 0),
    route(Method::Post, "/v1/jobs", 0, 11, 0),
    route(Method::Get, "/v1/jobs", 0, 11, 0),
    route(Method::Get, "/v1/jobs/{id}", 0, 11, 0),
    route(Method::Delete, "/v1/jobs/{id}", 0, 11, 0),
    route(Method::Get, "/v1/jobs/{id}/result", 0, 11, 0),
    route(Method::Post, "/v1/exports", 0, 11, 0),
    route(Method::Get, "/v1/exports/{id}", 0, 11, 0),
    route(Method::Get, "/v1/exports/{id}/file", 0, 11, 0),
    route(Method::Post, "/v1/pages", 0, 11, 0),
    route(Method::Get, "/v1/pages/{id}/{n}", 0, 11, 0),
    route(Method::Get, "/v1/admin/status", 0, 12, 0),
    route(Method::Get, "/v1/admin/requests", 0, 12, 0),
    route(Method::Delete, "/v1/admin/requests/{id}", 0, 12, 0),
    route(Method::Get, "/v1/admin/alarms", 0, 12, 0),
    route(Method::Post, "/v1/admin/alarms/{id}/acknowledge", 0, 12, 0),
    route(Method::Post, "/v1/admin/config/reload", 0, 12, 0),
    route(Method::Get, "/v1/admin/models", 0, 3, 0),
    route(Method::Post, "/v1/admin/models", 0, 3, 0),
    route(
        Method::Post,
        "/v1/admin/models/{version}/rehearse",
        0,
        12,
        0,
    ),
    route(Method::Post, "/v1/admin/models/{version}/propose", 0, 3, 0),
    route(Method::Post, "/v1/admin/models/{version}/approve", 0, 3, 0),
    route(Method::Post, "/v1/admin/models/{version}/activate", 0, 3, 0),
    route(
        Method::Post,
        "/v1/admin/models/{version}/withdraw",
        0,
        12,
        0,
    ),
    route(Method::Post, "/v1/admin/models/rollback", 0, 12, 0),
    route(Method::Get, "/v1/admin/publications", 0, 12, 0),
    route(Method::Get, "/v1/admin/cache", 0, 7, 0),
    route(Method::Post, "/v1/admin/cache/purge", 0, 7, 0),
    route(Method::Get, "/v1/admin/warm-plan", 0, 12, 0),
    route(Method::Put, "/v1/admin/warm-plan", 0, 12, 0),
    route(Method::Post, "/v1/admin/keys/{use}/rotate", 0, 12, 0),
    route(Method::Post, "/v1/admin/keys/{use}/revoke", 0, 12, 0),
    route(Method::Post, "/v1/admin/drain", 0, 12, 0),
    route(Method::Post, "/v1/admin/repeat", 0, 12, 0),
    route(Method::Get, "/v1/openapi.json", 0, 3, 0),
    route(
        Method::Get,
        "/.well-known/oauth-protected-resource",
        0,
        2,
        0,
    ),
    route(Method::Get, "/.well-known/accipiter-receipt-keys", 0, 3, 0),
    route(Method::Get, "/healthz", 0, 2, 0),
    route(Method::Get, "/readyz", 0, 2, 0),
];

/// One entry of the table: `method template`, offered from `major.minor.patch` on.
const fn route(
    method: Method,
    template: &'static str,
    major: u16,
    minor: u16,
    patch: u16,
) -> Route {
    Route::new(
        method,
        PathTemplate::new(template),
        Version::new(major, minor, patch),
    )
}

#[cfg(test)]
mod tests {
    use super::ROUTES;
    use std::collections::BTreeSet;

    #[test]
    fn api_8_2_every_route_is_listed_once() {
        let distinct: BTreeSet<_> = ROUTES
            .iter()
            .map(|route| (route.method(), route.path()))
            .collect();
        assert_eq!(distinct.len(), ROUTES.len());
    }
}
