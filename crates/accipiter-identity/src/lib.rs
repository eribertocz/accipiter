//! Validate access tokens and produce the identity.
//!
//! [`IdentitySettings`] holds the trusted issuers (IDN-2); [`JwtValidator`] runs the checks of
//! IDN-3 in their order with the keys of a [`KeySource`], and builds the identity of IDN-5 to
//! IDN-8, and verifies the `DPoP` proof of an issuer that requires one (IDN-10).
//! [`FetchedKeySource`] reads the keys of the issuers over HTTPS and keeps them in memory
//! (IDN-2.4, IDN-4). [`Introspector`] checks with an issuer that declares `introspection` that a
//! token is still active (IDN-9). The token never appears in any output of this crate
//! (IDN-1.7), and is never sent to any other service (IDN-1.8), except to the introspection
//! endpoint of its own issuer, which IDN-9.5 requires. In development mode, [`DevelopmentIssuer`] is the test issuer
//! (IDN-12); [`Check`] names the checks the permission simulator prints (IDN-13.4).
//! [`clock_skews`] compares the clock with the `Date` of each issuer's discovery response at
//! start-up (OPS-1.4). [`issuer_reachability`] checks, reading only, that each issuer gives
//! usable keys, for `accipiter check --connect` (ADM-2.4a). [`ComparedIssuers`] holds the fields
//! of the issuers whose changes are recorded in the audit log (AUD-3.6).
//!
//! The trusted issuers come from the `[identity]` table of the configuration (IDN-2):
//!
//! ```
//! use accipiter_identity::{IdentitySettings, RawIdentitySection};
//!
//! let raw: RawIdentitySection = toml::from_str(
//!     r#"
//!     resource = "https://a.test.example"
//!
//!     [[issuers]]
//!     id = "partners"
//!     issuer = "https://login.test.example/p"
//!     user_type = "external"
//!     lane = "external"
//!     advertise = false
//!     max_scopes = []
//!     "#,
//! )
//! .unwrap();
//! let settings = IdentitySettings::from_raw(raw).unwrap();
//! assert_eq!(settings.issuers().len(), 1);
//! assert_eq!(settings.issuers()[0].id().as_str(), "partners");
//! ```

#![forbid(unsafe_code)]

mod algorithm;
mod clock_check;
mod compared_issuers;
mod configuration;
mod development;
mod explanation;
mod fetching;
mod installation_transport;
mod introspection;
mod keys;
mod reachability;
mod sender;
mod validation;

pub use algorithm::{Algorithm, AlgorithmNameError};
pub use clock_check::{ClockSkew, clock_skews};
pub use compared_issuers::{ComparedIssuer, ComparedIssuers, TrustBundleUnreadable};
pub use configuration::{
    ClaimPath, ConfigurationError, ConfigurationProblem, Environment, IdentitySettings,
    IssuerSettings, RawIdentitySection, RawIntrospection, RawIssuer, RawSenderConstraint,
    RawUserType,
};
pub use development::{DevelopmentIssuer, DevelopmentKeySource};
pub use explanation::Check;
pub use fetching::{
    FetchLimits, FormPost, HttpsResponse, HttpsTransport, HyperTransport, HyperTransportError,
    LoopbackTarget, TransportFailure, loopback_targets,
};
pub use installation_transport::InstallationTransport;
pub use introspection::{ClientSecret, Introspection, Introspector, NoIntrospection};
pub use keys::{
    FetchedKeySource, KeySet, KeySetError, KeySource, KeysUnavailable, StaticKeySource,
};
pub use reachability::issuer_reachability;
pub use validation::{Explained, JwtValidator};

/// Accipiter loads every model with `grant_authenticated_to_all = false`. It is not
/// configurable (IDN-7.7).
pub const GRANT_AUTHENTICATED_TO_ALL: bool = false;
