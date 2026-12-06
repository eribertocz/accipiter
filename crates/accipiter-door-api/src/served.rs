//! The functions of a token that this version serves, rather than answering
//! `ACC_NOT_YET_AVAILABLE` (API-2.11): the query, the status and the cancellation of a request,
//! its receipt and the API description.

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
            _ => None,
        }
    }
}
