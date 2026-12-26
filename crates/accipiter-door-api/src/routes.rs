//! The route table of the API door: every route the API offers, in the order of the API
//! description (API-8.2, TEC-5.2).
//!
//! The table is checked against `spec/doors/api/openapi.yaml` by `just openapi`: every route is an
//! operation of the description and the reverse, and the version, the operation, the scopes and
//! the query parameters of each route equal its `x-accipiter-since`, `operationId`,
//! `x-accipiter-scopes` and parameters `in: query`.

use accipiter_core::Scope;

use crate::route::Method::{Delete, Get, Post, Put};
use crate::route::{Method, PathTemplate, Route, Version};

const DISCOVER: Scope = Scope::Discover;
const QUERY: Scope = Scope::Query;
const BACKGROUND: Scope = Scope::Background;
const EXPORT: Scope = Scope::Export;
const AUDIT: Scope = Scope::Audit;
const OPERATE: Scope = Scope::Operate;
const ADMIN: Scope = Scope::Admin;

const V0_2: Version = Version::new(0, 2, 0);
const V0_3: Version = Version::new(0, 3, 0);
const V0_4: Version = Version::new(0, 4, 0);
const V0_5: Version = Version::new(0, 5, 0);
const V0_6: Version = Version::new(0, 6, 0);
const V0_7: Version = Version::new(0, 7, 0);
const V0_8: Version = Version::new(0, 8, 0);
const V0_11: Version = Version::new(0, 11, 0);
const V0_9: Version = Version::new(0, 9, 0);
const V0_12: Version = Version::new(0, 12, 0);

/// Every route of the API, with its operation, its scopes and the first version that offers it.
pub const ROUTES: &[Route] = &[
    route(Post, "/v1/query", "query", &[QUERY], V0_3),
    route(Post, "/v1/query/check", "checkQuery", &[QUERY], V0_11),
    route(Post, "/v1/batch", "createBatch", &[QUERY], V0_11),
    route(Get, "/v1/requests/{id}", "getRequest", &[QUERY], V0_3),
    route(Delete, "/v1/requests/{id}", "cancelRequest", &[QUERY], V0_3),
    route(
        Get,
        "/v1/requests/{id}/result",
        "getBatchResult",
        &[QUERY],
        V0_11,
    ),
    route(
        Post,
        "/v1/sessions",
        "openSession",
        &[QUERY, DISCOVER],
        V0_4,
    ),
    route(
        Get,
        "/v1/sessions/current",
        "describeSession",
        &[QUERY, DISCOVER],
        V0_4,
    ),
    route(
        Delete,
        "/v1/sessions/current",
        "closeSession",
        &[QUERY, DISCOVER],
        V0_4,
    ),
    route(
        Get,
        "/v1/sessions/current/news",
        "sessionNews",
        &[QUERY, DISCOVER],
        V0_4,
    ),
    route(
        Post,
        "/v1/sessions/current/renew",
        "renewSession",
        &[QUERY, DISCOVER],
        V0_4,
    ),
    route(
        Get,
        "/v1/sessions/current/summary",
        "sessionSummary",
        &[QUERY],
        V0_6,
    ),
    route(Get, "/v1/receipts/{id}", "getReceipt", &[QUERY], V0_3),
    route(Post, "/v1/receipts/verify", "verifyReceipt", &[], V0_6),
    route(
        Post,
        "/v1/receipts/compare",
        "compareReceipts",
        &[QUERY, AUDIT],
        V0_6,
    ),
    route(
        Get,
        "/v1/receipts/{id}/full",
        "getFullReceipt",
        &[AUDIT],
        V0_6,
    ),
    route(
        Get,
        "/v1/receipts/{id}/technical",
        "getTechnicalReceipt",
        &[OPERATE],
        V0_6,
    ),
    route(Get, "/v1/catalog", "getCatalog", &[DISCOVER], V0_7)
        .with_query_parameters(&["view", "limit", "cursor"]),
    route(
        Post,
        "/v1/catalog/element",
        "getCatalogElement",
        &[DISCOVER],
        V0_7,
    ),
    route(
        Post,
        "/v1/catalog/search",
        "searchCatalog",
        &[DISCOVER],
        V0_7,
    ),
    route(
        Post,
        "/v1/catalog/combinable",
        "combinable",
        &[DISCOVER],
        V0_7,
    ),
    route(
        Get,
        "/v1/catalog/changes",
        "catalogChanges",
        &[DISCOVER],
        V0_7,
    ),
    route(Post, "/v1/values", "fieldValues", &[DISCOVER, QUERY], V0_7),
    route(
        Post,
        "/v1/values/search",
        "searchValues",
        &[DISCOVER, QUERY],
        V0_7,
    ),
    route(Get, "/v1/freshness", "freshness", &[DISCOVER], V0_7),
    route(Get, "/v1/capabilities", "capabilities", &[], V0_7),
    route(Post, "/v1/explain", "explain", &[AUDIT, OPERATE], V0_7),
    route(Get, "/v1/audit/mine", "myQueries", &[QUERY], V0_5)
        .with_query_parameters(&["from", "to", "limit", "cursor"]),
    route(Post, "/v1/audit/search", "searchAudit", &[AUDIT], V0_5),
    route(Post, "/v1/audit/verify", "verifyAudit", &[AUDIT], V0_5),
    route(Get, "/v1/usage", "usage", &[OPERATE, ADMIN], V0_5)
        .with_query_parameters(&["from", "to"]),
    route(Post, "/v1/jobs", "createJob", &[QUERY, BACKGROUND], V0_11),
    route(Get, "/v1/jobs", "listJobs", &[QUERY], V0_11),
    route(Get, "/v1/jobs/{id}", "getJob", &[QUERY], V0_11),
    route(Delete, "/v1/jobs/{id}", "cancelJob", &[QUERY], V0_11),
    route(Get, "/v1/jobs/{id}/result", "getJobResult", &[QUERY], V0_11),
    route(Post, "/v1/exports", "createExport", &[QUERY, EXPORT], V0_11),
    route(
        Get,
        "/v1/exports/{id}",
        "getExport",
        &[QUERY, EXPORT],
        V0_11,
    ),
    route(
        Get,
        "/v1/exports/{id}/file",
        "downloadExport",
        &[QUERY, EXPORT],
        V0_11,
    ),
    route(Post, "/v1/pages", "createPages", &[QUERY], V0_11),
    route(Get, "/v1/pages/{id}/{n}", "getPage", &[QUERY], V0_11),
    route(Get, "/v1/admin/status", "adminStatus", &[OPERATE], V0_9),
    route(
        Get,
        "/v1/admin/requests",
        "adminRequests",
        &[OPERATE],
        V0_12,
    ),
    route(
        Delete,
        "/v1/admin/requests/{id}",
        "adminCancelRequest",
        &[OPERATE],
        V0_12,
    ),
    route(Get, "/v1/admin/alarms", "adminAlarms", &[OPERATE], V0_12),
    route(
        Post,
        "/v1/admin/alarms/{id}/acknowledge",
        "adminAcknowledgeAlarm",
        &[OPERATE],
        V0_12,
    ),
    route(
        Post,
        "/v1/admin/config/reload",
        "adminReloadConfig",
        &[ADMIN],
        V0_12,
    ),
    route(Get, "/v1/admin/models", "adminListModels", &[ADMIN], V0_3),
    route(
        Post,
        "/v1/admin/models",
        "adminRegisterModel",
        &[ADMIN],
        V0_3,
    ),
    route(
        Post,
        "/v1/admin/models/{version}/rehearse",
        "adminRehearseModel",
        &[ADMIN],
        V0_12,
    ),
    route(
        Post,
        "/v1/admin/models/{version}/propose",
        "adminProposeModel",
        &[ADMIN],
        V0_3,
    ),
    route(
        Post,
        "/v1/admin/models/{version}/approve",
        "adminApproveModel",
        &[ADMIN],
        V0_3,
    ),
    route(
        Post,
        "/v1/admin/models/{version}/activate",
        "adminActivateModel",
        &[ADMIN],
        V0_3,
    ),
    route(
        Post,
        "/v1/admin/models/{version}/withdraw",
        "adminWithdrawModel",
        &[ADMIN],
        V0_12,
    ),
    route(
        Post,
        "/v1/admin/models/rollback",
        "adminRollbackModel",
        &[ADMIN],
        V0_12,
    ),
    route(
        Get,
        "/v1/admin/publications",
        "adminPublications",
        &[OPERATE],
        V0_12,
    ),
    route(Get, "/v1/admin/cache", "adminCache", &[ADMIN], V0_8),
    route(
        Post,
        "/v1/admin/cache/purge",
        "adminPurgeCache",
        &[ADMIN],
        V0_8,
    ),
    route(
        Get,
        "/v1/admin/warm-plan",
        "adminGetWarmPlan",
        &[ADMIN],
        V0_12,
    ),
    route(
        Put,
        "/v1/admin/warm-plan",
        "adminPutWarmPlan",
        &[ADMIN],
        V0_12,
    ),
    route(
        Post,
        "/v1/admin/keys/{use}/rotate",
        "adminRotateKey",
        &[ADMIN],
        V0_12,
    ),
    route(
        Post,
        "/v1/admin/keys/{use}/revoke",
        "adminRevokeKey",
        &[ADMIN],
        V0_12,
    ),
    route(Post, "/v1/admin/drain", "adminDrain", &[ADMIN], V0_12),
    route(Post, "/v1/admin/repeat", "adminRepeat", &[AUDIT], V0_12),
    route(Get, "/v1/openapi.json", "getOpenApi", &[], V0_3),
    route(
        Get,
        "/.well-known/oauth-protected-resource",
        "resourceMetadata",
        &[],
        V0_2,
    ),
    route(
        Get,
        "/.well-known/accipiter-receipt-keys",
        "receiptKeys",
        &[],
        V0_3,
    ),
    route(Get, "/healthz", "healthz", &[], V0_2),
    route(Get, "/readyz", "readyz", &[], V0_2),
];

/// One entry of the table: `method template`, the operation `operation` listing `scopes`,
/// offered from `since` on.
const fn route(
    method: Method,
    template: &'static str,
    operation: &'static str,
    scopes: &'static [Scope],
    since: Version,
) -> Route {
    Route::new(
        method,
        PathTemplate::new(template),
        operation,
        scopes,
        since,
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
