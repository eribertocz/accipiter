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

#![forbid(unsafe_code)]

mod cors;
mod development_token;
mod form;
mod handler;
mod identity_responses;
mod later;
mod matching;
mod media;
mod network_origin;
mod open_functions;
mod presented;
pub mod problem;
mod protected;
mod request_count;
mod responses;
pub mod route;
pub mod routes;
mod server;
mod settings;
mod tls;

pub use server::{ApiDoor, DoorError, start};
pub use settings::{
    AllowedOrigins, ApiDoorSettings, DoorSwitch, ForwardedForHeader, ResourceMetadata,
    SettingsError, SettingsProblem, TlsIdentity, Transport,
};
pub use tls::TlsError;
