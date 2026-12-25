//! Reading the documents and keys of issuers over HTTPS (IDN-2.4, IDN-4.4).
//!
//! This is the one outbound HTTPS client that ENG-1.6 allows outside the doors. It sends `GET`
//! requests without any credential, and one `POST` request: the introspection form, the only
//! request that carries the token, to the introspection endpoint of its issuer (IDN-9.5, the
//! exception to IDN-1.8). With plain HTTP on one computer it reaches, without HTTPS, only this
//! computer (IDN-2.4c).

mod document;
mod form;
mod hyper_transport;
mod loopback;
mod transport;
mod trust_bundle;
mod waiting;

pub(crate) use document::{FetchFailure, fetch_document};
pub(crate) use form::post_form;
pub use hyper_transport::{HyperTransport, HyperTransportError};
pub use loopback::{LoopbackTarget, loopback_targets};
pub use transport::{FetchLimits, FormPost, HttpsResponse, HttpsTransport, TransportFailure};
pub(crate) use waiting::on_blocking_thread;
