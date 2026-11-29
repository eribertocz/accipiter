//! Reading the documents and keys of issuers over HTTPS (IDN-2.4, IDN-4.4).
//!
//! This is the one outbound HTTPS client that ENG-1.6 allows outside the doors. It sends only
//! `GET` requests without any credential, so no token ever reaches an issuer (IDN-1.8).

mod address;
mod document;
mod hyper_transport;
mod transport;

pub use address::DevelopmentMode;
pub(crate) use document::{FetchFailure, fetch_document};
pub use hyper_transport::{HyperTransport, HyperTransportError};
pub use transport::{FetchLimits, HttpsResponse, HttpsTransport, TransportFailure};
