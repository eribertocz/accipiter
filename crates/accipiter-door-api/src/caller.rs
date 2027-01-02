//! The caller of a request that requires a token: which path of the core identifies it, checks
//! its scopes and records what refuses it (IDN-1.2, AUD-2.2).

use std::net::IpAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door as DoorName;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::{
    AdminReceived, AuthenticationFailure, DiscoverReceived, Identity, PresentedToken, QueryPath,
    Received, RequestId, RequestPath, RequestPlace, SessionReceived,
};
use accipiter_http::responses::problem_of;
use axum::response::Response;
use serde_json::Map;

use crate::protected::Door;
use crate::route::Route;
use crate::served::ServedFunction;

/// How a request is authenticated: a query, the creation of what computes a stored result or
/// the collection of one through the data request path, which records every
/// rejection in the audit log (REC-11.1, AUD-2.2); a session function and an administration
/// function through the core as well, which records it as `request` (AUD-2.5) or `admin`
/// (AUD-2.2); a discover function through the core too, recorded as `request` (DIS-1.7a); any other
/// function through the first stages.
pub(crate) enum Caller<'a> {
    Query(&'a Arc<QueryPath>, Received),
    Session(&'a Arc<QueryPath>, SessionReceived),
    Admin(&'a Arc<QueryPath>, AdminReceived),
    Discover(&'a Arc<QueryPath>, DiscoverReceived),
    Other(&'a RequestPath),
}

impl<'a> Caller<'a> {
    /// The caller of a request at `path` to the route `route`, if the path names one. A query and
    /// a discover function are counted among the simultaneous requests of their user as long as
    /// `place` is held (LIM-4.3).
    pub(crate) fn of(
        door: &Door<'a>,
        route: Option<Route>,
        path: &str,
        request_id: RequestId,
        place: &RequestPlace,
    ) -> Self {
        let served = route.and_then(ServedFunction::of);
        match (served, route) {
            (Some(function), _) if function.is_over_data() => {
                let purpose = if function == ServedFunction::ExportFile {
                    Purpose::ExportDownload
                } else {
                    Purpose::Query
                };
                Self::query(door, request_id, purpose, place)
            }
            (Some(function), Some(route)) if function.is_session() => Self::Session(
                door.query,
                door.query
                    .received_session(request_id, DoorName::Api, route.operation()),
            ),
            (Some(function), Some(route)) if function.is_administration() => Self::Admin(
                door.query,
                crate::admin_models::received(route, path, request_id),
            ),
            (Some(function), Some(route)) if function.is_discover() => {
                let called = crate::discover::core_function(function, route);
                let received = door
                    .query
                    .received_discover(request_id, DoorName::Api, called)
                    .answered_in(place);
                Self::Discover(door.query, received)
            }
            _ => Self::Other(door.path),
        }
    }

    /// The caller of a request that the data request path receives. The door can answer the job
    /// that a query becomes (JOB-4.3a).
    fn query(
        door: &Door<'a>,
        request_id: RequestId,
        purpose: Purpose,
        place: &RequestPlace,
    ) -> Self {
        let received = door
            .query
            .received(request_id, DoorName::Api, purpose)
            .answered_in(place)
            .taking_jobs();
        Self::Query(door.query, received)
    }

    /// The identity of the caller, or why it is not authenticated.
    pub(crate) async fn identify(
        &self,
        request_id: RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        match self {
            Self::Query(query, received) => query.identify(received, origin, presented).await,
            Self::Session(query, received) => {
                query.identify_session(received, origin, presented).await
            }
            Self::Admin(query, received) => query.identify_admin(received, origin, presented).await,
            Self::Discover(query, received) => {
                query.identify_discover(received, origin, presented).await
            }
            Self::Other(path) => path.authenticate(&request_id, origin, presented).await,
        }
    }

    /// The answer `code`, recorded in the audit log for a query and an administration function
    /// (REC-11.1, AUD-2.2).
    pub(crate) async fn refuse(
        &self,
        identity: &Identity,
        code: ErrorCode,
        request_id: RequestId,
    ) -> Response {
        match self {
            Self::Query(query, received) => {
                if let Ok(document) = AccipiterError::new(code, request_id).document() {
                    query
                        .record_rejected(received, Some(identity), &document)
                        .await;
                }
            }
            Self::Session(query, received) => {
                if let Ok(document) = AccipiterError::new(code, request_id).document() {
                    query
                        .record_session_rejected(received, Some(identity), &document)
                        .await;
                }
            }
            Self::Admin(query, received) => {
                query
                    .record_admin_rejected(received, Some(identity), code)
                    .await;
            }
            Self::Discover(query, received) => {
                if let Ok(document) = AccipiterError::new(code, request_id).document() {
                    query
                        .record_discover_rejected(received, Some(identity), &document)
                        .await;
                }
            }
            Self::Other(_) => {}
        }
        problem_of(code, request_id, Map::new())
    }

    /// Whether `identity` holds the scopes of `route`; a rejection is recorded.
    pub(crate) async fn require_scopes(
        &self,
        request_id: RequestId,
        identity: &Identity,
        route: Route,
    ) -> bool {
        match self {
            Self::Query(query, received) => query
                .require_scopes(received, identity, route.scopes())
                .await
                .is_ok(),
            Self::Session(query, received) => query
                .require_session_scopes(received, identity, route.scopes())
                .await
                .is_ok(),
            Self::Admin(query, received) => query
                .require_admin_scopes(received, identity, route.scopes())
                .await
                .is_ok(),
            Self::Discover(query, received) => {
                let any = ServedFunction::of(route).is_some_and(ServedFunction::accepts_any_scope);
                let scopes = route.scopes();
                if any {
                    let checked = query.require_discover_scopes(received, identity, scopes);
                    checked.await.is_ok()
                } else {
                    let checked = query.require_every_discover_scope(received, identity, scopes);
                    checked.await.is_ok()
                }
            }
            Self::Other(path) => {
                ServedFunction::of(route).is_some_and(|function| function.permits(route, identity))
                    || path
                        .require_scopes(&request_id, identity, route.scopes())
                        .is_ok()
            }
        }
    }
}
