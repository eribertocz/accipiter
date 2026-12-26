//! One door: the API door.
//!
//! The door only translates (API-1.1): it reads each HTTP request, asks the core to
//! authenticate it, and writes the response. It holds the [route table](routes::ROUTES) that
//! the `openapi` check compares with `spec/doors/api/openapi.yaml` (API-8.2, TEC-5.2), and the
//! [RFC 9457 form](problem::problem) of an error document (ERR-3.1).
//!
//! In 0.2.0 it [starts](start) an HTTPS server, TLS 1.3 only, with HTTP/2 and HTTP/1.1
//! (API-2.1), or an unencrypted one behind equipment that terminates TLS (API-2.2), and serves:
//!
//! - the protected resource metadata, without a token (IDN-11.1, IDN-11.2);
//! - `/healthz` and `/readyz`, without a token and with the status code only (API-9);
//! - every other route of the table, a function of a later version: the token, then its
//!   scopes, then `ACC_NOT_YET_AVAILABLE` (API-2.11, RDM-4.1);
//! - in development mode only, `POST /dev/token`, without a token (IDN-12.7).
//!
//! In 0.3.0 it also serves, with a token: `POST /v1/query`, which runs the data request path of
//! the core and delivers the result in `json` or as an Arrow IPC stream (API-3, API-4.1);
//! `GET /v1/receipts/{id}`, the kept receipt of an `arrow` result (API-4.2);
//! `GET /v1/requests/{id}` and `DELETE /v1/requests/{id}`, the status of a request and its
//! cancellation, from any replica (API-6); and
//! `GET /v1/openapi.json`, the [API description](description) (API-8.1); and the
//! administration of the model registry, `GET` and `POST /v1/admin/models` and
//! `POST /v1/admin/models/{version}/propose`, `/approve` and `/activate`, each recorded in the
//! audit log before it is applied (ADM-1.1, ADM-1.2, ADM-3).
//!
//! From 0.4.0 it holds at most 4096 connections open, pauses after a failure to accept, and
//! closes without a response a connection whose handshake, headers or body are too slow, or
//! that carries no request for too long (API-2.12).
//!
//! From 0.5.0 it also serves the reads of the audit log, each recorded before it is delivered
//! (AUD-2.4): `POST /v1/audit/search`, `GET /v1/audit/mine`, `POST /v1/audit/verify` and
//! `GET /v1/usage` (AUD-8.1a, AUD-8.2a, AUD-8.3a, AUD-8.5a).
//!
//! From 0.6.0 it also serves `POST /v1/receipts/verify`, with any valid token (RCP-6.2a), and the
//! auditor and operator levels of a receipt and the comparison of two requests:
//! `GET /v1/receipts/{id}/full`, `GET /v1/receipts/{id}/technical` and
//! `POST /v1/receipts/compare` (RCP-6.4a, RCP-6.5a, RCP-6.7a).
//!
//! From 0.7.0 it also serves four discover functions: the values of a field, `POST /v1/values`
//! (DIS-5), the freshness of the datasets, `GET /v1/freshness` (DIS-6), what the caller can do,
//! `GET /v1/capabilities` (DIS-7), and the explanation of a question, `POST /v1/explain`
//! (DIS-8.1).
//!
//! **An Arrow stream without its end-of-stream marker MUST be treated as invalid (API-3.8).** A
//! result that fails after data was sent is cut without the marker and its connection aborted
//! (API-3.7); a result whose receipt `GET /v1/receipts/{id}` does not give is invalid too
//! (API-4.4).
//!
//! Every route of the door has the `operationId` that `doors/api/openapi.yaml` gives it, which the
//! audit log records as the action of an administration request (API-8, AUD-3.5a):
//!
//! ```
//! use accipiter_door_api::routes::ROUTES;
//!
//! let register = ROUTES
//!     .iter()
//!     .find(|route| route.operation() == "adminRegisterModel")
//!     .unwrap();
//! assert_eq!(register.path().as_str(), "/v1/admin/models");
//! ```

#![forbid(unsafe_code)]

mod accept;
mod activity;
mod admin_cache;
mod admin_models;
mod admin_status;
mod arrow_stream;
mod audit_reading;
mod body;
mod calendar;
mod caller;
mod catalog;
mod client_stream;
mod connections;
mod content;
mod cors;
mod delivery;
pub mod description;
mod development_token;
mod discover;
mod form;
mod handler;
mod identity_responses;
mod json_result;
mod json_values;
mod later;
mod linger;
mod matching;
mod media;
mod network_origin;
mod open_answer;
mod open_functions;
mod presented;
pub mod problem;
mod protected;
mod query;
mod receipt;
mod receipt_levels;
mod receipt_verification;
mod request_count;
mod request_status;
mod responses;
pub mod route;
pub mod routes;
mod served;
mod server;
mod sessions;
mod settings;
mod tls;
mod watched;

#[cfg(test)]
#[path = "../build/yaml.rs"]
mod yaml_subset;
#[cfg(test)]
mod yaml_subset_tests;

pub use connections::Listener;
pub use server::{ApiDoor, DoorError, start};
pub use settings::{
    AllowedOrigins, ApiDoorSettings, DoorSwitch, ForwardedForHeader, ResourceMetadata,
    SettingsError, SettingsProblem, TlsIdentity, Transport,
};
pub use tls::TlsError;
