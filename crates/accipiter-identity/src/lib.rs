//! Validate access tokens and produce the identity.
//!
//! [`IdentitySettings`] holds the trusted issuers (IDN-2); [`JwtValidator`] runs the checks of
//! IDN-3 in their order with the keys of a [`KeySource`], and builds the identity of IDN-5 to
//! IDN-8, and verifies the `DPoP` proof of an issuer that requires one (IDN-10).
//! [`FetchedKeySource`] reads the keys of the issuers over HTTPS and keeps them in memory
//! (IDN-2.4, IDN-4). The token never appears in any output of this crate (IDN-1.7), and is never
//! sent to an issuer (IDN-1.8).

#![forbid(unsafe_code)]

mod algorithm;
pub mod base64url;
mod configuration;
mod fetching;
mod keys;
mod sender;
mod validation;

pub use algorithm::{Algorithm, AlgorithmNameError};
pub use configuration::{
    ClaimPath, ConfigurationError, ConfigurationProblem, IdentitySettings, IssuerSettings,
    RawIdentitySection, RawIssuer, RawSenderConstraint, RawUserType,
};
pub use fetching::{
    DevelopmentMode, FetchLimits, HttpsResponse, HttpsTransport, HyperTransport,
    HyperTransportError, TransportFailure,
};
pub use keys::{
    FetchedKeySource, KeySet, KeySetError, KeySource, KeysUnavailable, StaticKeySource,
};
pub use validation::JwtValidator;

/// Accipiter loads every model with `grant_authenticated_to_all = false`. It is not
/// configurable (IDN-7.7).
pub const GRANT_AUTHENTICATED_TO_ALL: bool = false;
