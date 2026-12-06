//! The functions of a token that this version serves, rather than answering
//! `ACC_NOT_YET_AVAILABLE` (API-2.11): the query, the status and the cancellation of a request,
//! its receipt, the API description and the administration of the model registry.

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
            (Method::Get, "/v1/admin/models") => Some(Self::ListModels),
            (Method::Post, "/v1/admin/models") => Some(Self::RegisterModel),
            (Method::Post, "/v1/admin/models/{version}/propose") => Some(Self::ProposeModel),
            (Method::Post, "/v1/admin/models/{version}/approve") => Some(Self::ApproveModel),
            (Method::Post, "/v1/admin/models/{version}/activate") => Some(Self::ActivateModel),
            _ => None,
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
        )
    }
}
