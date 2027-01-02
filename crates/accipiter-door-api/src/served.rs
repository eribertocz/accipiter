//! The functions of a token that this version serves, rather than answering
//! `ACC_NOT_YET_AVAILABLE` (API-2.11): the query, the status and the cancellation of a request,
//! its receipt, the API description, the session routes, the administration of the model
//! registry, from 0.5.0, the reads of the audit log and, from 0.6.0, the verification of a
//! receipt, its auditor and operator levels, the comparison of two requests and the session
//! summary; from 0.7.0, the functions over the catalog of a user, the values of a field and
//! the search over them, the freshness, the capabilities and the explanation of a question; from
//! 0.8.0, the usage and the purge of the result cache; from 0.9.0, the status of the replica; from 0.11.0, the
//! jobs, the exports, the pages and the batches.

use accipiter_core::{Identity, Scope};

use crate::route::{Method, Route};

/// A function of the table that requires a token and that the door serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServedFunction {
    /// `POST /v1/query` (API-3).
    Query,
    /// `POST /v1/jobs` (JOB-1.1).
    CreateJob,
    /// `GET /v1/jobs` (JOB-2.6).
    ListJobs,
    /// `GET /v1/jobs/{id}` (JOB-2.4).
    JobStatus,
    /// `DELETE /v1/jobs/{id}` (JOB-2.7).
    CancelJob,
    /// `GET /v1/jobs/{id}/result` (JOB-3.1).
    JobResult,
    /// `POST /v1/exports` (JOB-5.1).
    CreateExport,
    /// `GET /v1/exports/{id}` (JOB-5.1).
    ExportStatus,
    /// `GET /v1/exports/{id}/file` (JOB-5.4).
    ExportFile,
    /// `POST /v1/pages` (JOB-6.2a).
    CreatePages,
    /// `GET /v1/pages/{id}/{n}` (JOB-6.7).
    Page,
    /// `POST /v1/batch` (API-5.1).
    CreateBatch,
    /// `GET /v1/requests/{id}/result` (API-5.3).
    BatchResult,
    /// `GET /v1/requests/{id}` (API-6.1).
    RequestStatus,
    /// `DELETE /v1/requests/{id}` (API-6.2).
    CancelRequest,
    /// `GET /v1/receipts/{id}` (API-4.2).
    Receipt,
    /// `GET /v1/openapi.json` (API-8.1).
    Description,
    /// `POST /v1/sessions` (SES-3, SES-4).
    OpenSession,
    /// `GET /v1/sessions/current` (SES-5.1).
    DescribeSession,
    /// `GET /v1/sessions/current/news` (SES-5.2).
    SessionNews,
    /// `POST /v1/sessions/current/renew` (SES-5.3).
    RenewSession,
    /// `DELETE /v1/sessions/current` (SES-7.2).
    CloseSession,
    /// `GET /v1/sessions/current/summary` (RCP-6.8a).
    SessionSummary,
    /// `GET /v1/admin/models` (ADM-3.3).
    ListModels,
    /// `POST /v1/admin/models` (ADM-3.1).
    RegisterModel,
    /// `POST /v1/admin/models/{version}/propose` (ADM-3.4).
    ProposeModel,
    /// `POST /v1/admin/models/{version}/approve` (ADM-3.4).
    ApproveModel,
    /// `POST /v1/admin/models/{version}/activate` (ADM-3.4).
    ActivateModel,
    /// `GET /v1/admin/cache` (CCH-10.1).
    CacheUsage,
    /// `POST /v1/admin/cache/purge` (CCH-10.2).
    PurgeCache,
    /// `GET /v1/admin/status` (LIM-11.4a).
    ReplicaStatus,
    /// `POST /v1/audit/search` (AUD-8.1a).
    SearchAudit,
    /// `GET /v1/audit/mine` (AUD-8.2a).
    MyQueries,
    /// `POST /v1/audit/verify` (AUD-8.3a).
    VerifyAudit,
    /// `GET /v1/usage` (AUD-8.5a).
    Usage,
    /// `POST /v1/receipts/verify` (RCP-6.2a).
    VerifyReceipt,
    /// `GET /v1/receipts/{id}/full` (RCP-6.4a).
    FullReceipt,
    /// `GET /v1/receipts/{id}/technical` (RCP-6.5a).
    TechnicalReceipt,
    /// `POST /v1/receipts/compare` (RCP-6.7a).
    CompareReceipts,
    /// `GET /v1/catalog` (DIS-2.4a).
    Catalog,
    /// `POST /v1/catalog/element` (DIS-3.1a).
    CatalogElement,
    /// `POST /v1/catalog/search` (DIS-4.5a).
    SearchCatalog,
    /// `POST /v1/catalog/combinable` (DIS-3.2a).
    Combinable,
    /// `GET /v1/catalog/changes` (DIS-8.3a).
    CatalogChanges,
    /// `POST /v1/values` (DIS-5.3a).
    FieldValues,
    /// `POST /v1/values/search` (DIS-9.4a).
    SearchValues,
    /// `GET /v1/freshness` (DIS-6.1a).
    Freshness,
    /// `GET /v1/capabilities` (DIS-7.1a).
    Capabilities,
    /// `POST /v1/explain` (DIS-8.1a).
    Explain,
}

impl ServedFunction {
    /// The function of `route`, if the door serves it.
    pub(crate) fn of(route: Route) -> Option<Self> {
        let path = route.path();
        match (route.method(), path.as_str()) {
            (Method::Post, "/v1/query") => Some(Self::Query),
            (Method::Post, "/v1/jobs") => Some(Self::CreateJob),
            (Method::Get, "/v1/jobs") => Some(Self::ListJobs),
            (Method::Get, "/v1/jobs/{id}") => Some(Self::JobStatus),
            (Method::Delete, "/v1/jobs/{id}") => Some(Self::CancelJob),
            (Method::Get, "/v1/jobs/{id}/result") => Some(Self::JobResult),
            (Method::Post, "/v1/exports") => Some(Self::CreateExport),
            (Method::Get, "/v1/exports/{id}") => Some(Self::ExportStatus),
            (Method::Get, "/v1/exports/{id}/file") => Some(Self::ExportFile),
            (Method::Post, "/v1/pages") => Some(Self::CreatePages),
            (Method::Get, "/v1/pages/{id}/{n}") => Some(Self::Page),
            (Method::Post, "/v1/batch") => Some(Self::CreateBatch),
            (Method::Get, "/v1/requests/{id}/result") => Some(Self::BatchResult),
            (Method::Get, "/v1/requests/{id}") => Some(Self::RequestStatus),
            (Method::Delete, "/v1/requests/{id}") => Some(Self::CancelRequest),
            (Method::Get, "/v1/receipts/{id}") => Some(Self::Receipt),
            (Method::Get, "/v1/openapi.json") => Some(Self::Description),
            (Method::Post, "/v1/sessions") => Some(Self::OpenSession),
            (Method::Get, "/v1/sessions/current") => Some(Self::DescribeSession),
            (Method::Get, "/v1/sessions/current/news") => Some(Self::SessionNews),
            (Method::Post, "/v1/sessions/current/renew") => Some(Self::RenewSession),
            (Method::Delete, "/v1/sessions/current") => Some(Self::CloseSession),
            (Method::Get, "/v1/sessions/current/summary") => Some(Self::SessionSummary),
            (Method::Post, "/v1/audit/search") => Some(Self::SearchAudit),
            (Method::Get, "/v1/audit/mine") => Some(Self::MyQueries),
            (Method::Post, "/v1/audit/verify") => Some(Self::VerifyAudit),
            (Method::Get, "/v1/usage") => Some(Self::Usage),
            (Method::Post, "/v1/receipts/verify") => Some(Self::VerifyReceipt),
            (Method::Get, "/v1/receipts/{id}/full") => Some(Self::FullReceipt),
            (Method::Get, "/v1/receipts/{id}/technical") => Some(Self::TechnicalReceipt),
            (Method::Post, "/v1/receipts/compare") => Some(Self::CompareReceipts),
            (Method::Get, "/v1/catalog") => Some(Self::Catalog),
            (Method::Post, "/v1/catalog/element") => Some(Self::CatalogElement),
            (Method::Post, "/v1/catalog/search") => Some(Self::SearchCatalog),
            (Method::Post, "/v1/catalog/combinable") => Some(Self::Combinable),
            (Method::Get, "/v1/catalog/changes") => Some(Self::CatalogChanges),
            (Method::Post, "/v1/values") => Some(Self::FieldValues),
            (Method::Post, "/v1/values/search") => Some(Self::SearchValues),
            (Method::Get, "/v1/freshness") => Some(Self::Freshness),
            (Method::Get, "/v1/capabilities") => Some(Self::Capabilities),
            (Method::Post, "/v1/explain") => Some(Self::Explain),
            (method, path) => Self::of_administration(method, path),
        }
    }

    /// The function of `method` and `path` among those of the administration (ADM-10).
    fn of_administration(method: Method, path: &str) -> Option<Self> {
        match (method, path) {
            (Method::Get, "/v1/admin/models") => Some(Self::ListModels),
            (Method::Post, "/v1/admin/models") => Some(Self::RegisterModel),
            (Method::Post, "/v1/admin/models/{version}/propose") => Some(Self::ProposeModel),
            (Method::Post, "/v1/admin/models/{version}/approve") => Some(Self::ApproveModel),
            (Method::Post, "/v1/admin/models/{version}/activate") => Some(Self::ActivateModel),
            (Method::Get, "/v1/admin/cache") => Some(Self::CacheUsage),
            (Method::Post, "/v1/admin/cache/purge") => Some(Self::PurgeCache),
            (Method::Get, "/v1/admin/status") => Some(Self::ReplicaStatus),
            _ => None,
        }
    }

    /// Whether it is a function of the jobs that delivers no data and has no record of its own
    /// (JOB-1.2a).
    pub(crate) const fn is_job_reading(self) -> bool {
        matches!(
            self,
            Self::ListJobs | Self::JobStatus | Self::CancelJob | Self::ExportStatus
        )
    }

    /// Whether it is a function of the jobs, which an installation without them does not offer
    /// (JOB-1.6).
    pub(crate) const fn is_job(self) -> bool {
        self.is_job_reading() || (self.is_over_data() && !matches!(self, Self::Query))
    }

    /// Whether the data request path receives it: a query, the creation of what computes a result
    /// that is stored, or the collection of one.
    pub(crate) const fn is_over_data(self) -> bool {
        self.is_collection()
            || matches!(
                self,
                Self::Query
                    | Self::CreateJob
                    | Self::CreateExport
                    | Self::CreatePages
                    | Self::CreateBatch
            )
    }

    /// Whether it collects what is stored (JOB-3.1, JOB-5.4, JOB-6.7, API-5.3).
    pub(crate) const fn is_collection(self) -> bool {
        matches!(
            self,
            Self::JobResult | Self::ExportFile | Self::Page | Self::BatchResult
        )
    }

    /// Whether it is a session function, whose one end record the core writes (AUD-2.5).
    pub(crate) const fn is_session(self) -> bool {
        matches!(
            self,
            Self::OpenSession
                | Self::DescribeSession
                | Self::SessionNews
                | Self::RenewSession
                | Self::CloseSession
                | Self::SessionSummary
        )
    }

    /// Whether it is a function over the catalog of a user (DIS-2, DIS-3, DIS-8.2).
    pub(crate) const fn is_catalog(self) -> bool {
        matches!(
            self,
            Self::Catalog
                | Self::CatalogElement
                | Self::SearchCatalog
                | Self::Combinable
                | Self::CatalogChanges
        )
    }

    /// Whether it is a read of the audit log, whose `audit_read` record the core writes
    /// (AUD-2.4).
    pub(crate) const fn is_audit_read(self) -> bool {
        matches!(
            self,
            Self::SearchAudit | Self::MyQueries | Self::VerifyAudit | Self::Usage
        )
    }

    /// Whether it is a detailed level of a receipt or a comparison, which the core records
    /// before delivering (RCP-6.6, RCP-6.7a).
    pub(crate) const fn is_receipt_level(self) -> bool {
        matches!(
            self,
            Self::FullReceipt | Self::TechnicalReceipt | Self::CompareReceipts
        )
    }

    /// Whether it is a discover function, whose record the core writes (DIS-1.7a).
    pub(crate) const fn is_discover(self) -> bool {
        self.is_catalog()
            || matches!(
                self,
                Self::FieldValues
                    | Self::SearchValues
                    | Self::Freshness
                    | Self::Capabilities
                    | Self::Explain
            )
    }

    /// Whether any one of its scopes is enough, rather than all of them: Compare, with
    /// `accipiter:query` over one's own requests or `accipiter:audit` over any (RCP-6.7), the
    /// usage statistics, with `accipiter:operate` or `accipiter:admin` (AUD-8.5), explain, with
    /// `accipiter:audit` or `accipiter:operate` (DIS-8.1), and the session routes, with
    /// `accipiter:query` or `accipiter:discover` (SES-3).
    pub(crate) const fn accepts_any_scope(self) -> bool {
        self.is_session() || matches!(self, Self::CompareReceipts | Self::Usage | Self::Explain)
    }

    /// Whether the scopes of `identity` are enough to call it at `route`: what the check of its
    /// scopes admits, and what the capabilities list (DIS-7.1a).
    pub(crate) fn permits(self, route: Route, identity: &Identity) -> bool {
        let held = |scope: &Scope| identity.require_scope(*scope).is_ok();
        if self.accepts_any_scope() {
            route.scopes().iter().any(held)
        } else {
            route.scopes().iter().all(held)
        }
    }

    /// Whether it is an administration function, recorded in the audit log as `admin`
    /// (ADM-1.2, AUD-2.2).
    pub(crate) const fn is_administration(self) -> bool {
        matches!(
            self,
            Self::ListModels
                | Self::RegisterModel
                | Self::ProposeModel
                | Self::ApproveModel
                | Self::ActivateModel
                | Self::ReplicaStatus
        ) || self.is_cache()
    }

    /// Whether it reads its body and refuses itself one over the size limit, in its place among its
    /// checks (REC-2.5, ADM-3.1).
    pub(crate) const fn refuses_the_size(self) -> bool {
        matches!(
            self,
            Self::Query
                | Self::CreateJob
                | Self::CreateExport
                | Self::CreatePages
                | Self::CreateBatch
                | Self::RegisterModel
                | Self::PurgeCache
                | Self::OpenSession
                | Self::RenewSession
                | Self::FieldValues
                | Self::SearchValues
                | Self::Explain
                | Self::CatalogElement
                | Self::SearchCatalog
                | Self::Combinable
        )
    }

    /// Whether it is an administration function of the result cache (CCH-10).
    pub(crate) const fn is_cache(self) -> bool {
        matches!(self, Self::CacheUsage | Self::PurgeCache)
    }
}
