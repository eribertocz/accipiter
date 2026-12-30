//! What the doors that serve HTTP do alike (ENG-1.6): listening and TLS, connections and their
//! limits, the cut of a client that takes no data, the headers of a response, origins, the place
//! of the token, the network origin for the brake, the answers of identity and its metadata, the
//! problem document, what a client accepts, and the reading of a body within its limit.
//!
//! It knows no route and no tool: a door gives it the [router](axum::Router) of each connection
//! ([`Answering`]) and builds its answers from the functions here.
//!
//! The metadata of an installation, for example, is one document at an address that follows from
//! its resource (IDN-11.2):
//!
//! ```
//! use accipiter_http::ResourceMetadata;
//!
//! let issuers = ["https://login.company.example".to_owned()];
//! let metadata = ResourceMetadata::new("https://accipiter.company.example", &issuers, None)?;
//! assert_eq!(
//!     metadata.address(),
//!     "https://accipiter.company.example/.well-known/oauth-protected-resource"
//! );
//! # Ok::<(), accipiter_http::SettingsError>(())
//! ```

#![forbid(unsafe_code)]

pub mod accept;
mod activity;
mod answer_stream;
pub mod body;
mod client_stream;
mod connections;
mod content;
pub mod cors;
pub mod form;
pub mod identity_responses;
mod linger;
pub mod media;
mod network_origin;
mod open_answer;
pub mod presented;
mod problem;
pub mod request_count;
mod request_span;
pub mod responses;
mod server;
mod settings;
mod tls;
mod watched;

pub use activity::Activity;
pub use answer_stream::AnswerStream;
pub use client_stream::ClientStream;
pub use connections::Listener;
pub use network_origin::network_origin;
pub use open_answer::{HeldPlace, SlowClient};
pub use request_span::{RequestSpan, spawn_in_request};
pub use server::{Answering, OpenError, Socket};
pub use settings::{
    AllowedOrigins, ForwardedForHeader, METADATA_PATH, ResourceMetadata, SettingsError,
    SettingsProblem, TlsIdentity, Transport,
};
pub use tls::TlsError;
