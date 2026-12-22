//! The functions of a token that this version serves, rather than answering
//! `ACC_NOT_YET_AVAILABLE` (API-2.11): the query, the status and the cancellation of a request,
//! its receipt, the API description, the session routes, the administration of the model
//! registry, from 0.5.0, the reads of the audit log and, from 0.6.0, the session summary.

use crate::route::{Method, Route};

/// A function of the table that requires a token and that the door serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServedFunction {
    /// `POST /v1/query` (API-3).
    Query,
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
    /// `POST /v1/audit/search` (AUD-8.1a).
    SearchAudit,
    /// `GET /v1/audit/mine` (AUD-8.2a).
    MyQueries,
    /// `POST /v1/audit/verify` (AUD-8.3a).
    VerifyAudit,
    /// `GET /v1/usage` (AUD-8.5a).
    Usage,
}

impl ServedFunction {
    /// The function of `route`, if the door serves it.
    pub(crate) fn of(route: Route) -> Option<Self> {
        match (route.method(), route.path().as_str()) {
            (Method::Post, "/v1/query") => Some(Self::Query),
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
            (Method::Get, "/v1/admin/models") => Some(Self::ListModels),
            (Method::Post, "/v1/admin/models") => Some(Self::RegisterModel),
            (Method::Post, "/v1/admin/models/{version}/propose") => Some(Self::ProposeModel),
            (Method::Post, "/v1/admin/models/{version}/approve") => Some(Self::ApproveModel),
            (Method::Post, "/v1/admin/models/{version}/activate") => Some(Self::ActivateModel),
            (Method::Post, "/v1/audit/search") => Some(Self::SearchAudit),
            (Method::Get, "/v1/audit/mine") => Some(Self::MyQueries),
            (Method::Post, "/v1/audit/verify") => Some(Self::VerifyAudit),
            (Method::Get, "/v1/usage") => Some(Self::Usage),
            _ => None,
        }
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

    /// Whether it is a read of the audit log, whose `audit_read` record the core writes
    /// (AUD-2.4).
    pub(crate) const fn is_audit_read(self) -> bool {
        matches!(
            self,
            Self::SearchAudit | Self::MyQueries | Self::VerifyAudit | Self::Usage
        )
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
        )
    }
}
