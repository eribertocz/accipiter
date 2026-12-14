//! The settings of the API door: the `[doors.api]` keys, checked (API-1.4, API-2.2, API-2.6,
//! API-2.10, IDN-11.2).
//!
//! The program reads the configuration file and builds these settings; an invalid value is a
//! [`SettingsError`], and Accipiter does not start.

mod metadata;
mod origins;

pub(crate) use metadata::METADATA_PATH;
pub use metadata::ResourceMetadata;
pub use origins::AllowedOrigins;

use std::fmt;
use std::net::SocketAddr;

use accipiter_contracts::codes::ErrorCode;
use axum::http::HeaderName;

use crate::tls::TlsError;

/// Whether the door listens (API-1.4).
#[derive(Debug)]
pub enum DoorSwitch {
    /// `enabled = false`: the door does not listen on its port (API-1.4, RDM-4.2).
    Off,
    /// `enabled = true`, with the settings of the door.
    On(ApiDoorSettings),
}

/// The settings of a door that listens.
#[derive(Debug)]
pub struct ApiDoorSettings {
    /// `listen`: the address and port. With `tls.mode = "upstream"`, the only interface the
    /// door listens on (API-2.2).
    pub listen: SocketAddr,
    /// `allowed_origins` (API-2.6).
    pub allowed_origins: AllowedOrigins,
    /// `tls` (API-2.1, API-2.2).
    pub transport: Transport,
    /// The protected resource metadata (IDN-11.2).
    pub metadata: ResourceMetadata,
}

/// `tls.mode`: who encrypts the connection (API-2.1, API-2.2).
#[derive(Debug)]
pub enum Transport {
    /// `direct`: Accipiter offers TLS 1.3 only, with this certificate.
    Direct(TlsIdentity),
    /// `upstream`: equipment in front terminates TLS; the door listens unencrypted on the
    /// interface of `listen` only.
    Upstream {
        /// `tls.forwarded_for_header`, if set (API-2.10).
        forwarded_for_header: Option<ForwardedForHeader>,
    },
}

/// The certificate chain and the private key of the door, in PEM.
pub struct TlsIdentity {
    certificate_chain: Vec<u8>,
    private_key: Vec<u8>,
}

impl TlsIdentity {
    /// The certificate chain `certificate_chain` and the private key `private_key`, in PEM.
    /// They are read when the door starts.
    #[must_use]
    pub const fn new(certificate_chain: Vec<u8>, private_key: Vec<u8>) -> Self {
        Self {
            certificate_chain,
            private_key,
        }
    }

    /// The certificate chain, in PEM.
    pub(crate) fn certificate_chain(&self) -> &[u8] {
        &self.certificate_chain
    }

    /// The private key, in PEM.
    pub(crate) fn private_key(&self) -> &[u8] {
        &self.private_key
    }

    /// Checks that the door can offer TLS 1.3 with this certificate chain and key, as it does
    /// when it starts (API-2.1), so that a start-up can fail before anything else is built.
    ///
    /// # Errors
    ///
    /// [`TlsError`] when the chain holds no PEM certificate, the key is not one PEM private
    /// key, or the key does not match the certificate.
    pub fn check(&self) -> Result<(), TlsError> {
        crate::tls::acceptor(self).map(drop)
    }
}

impl Drop for TlsIdentity {
    /// Overwrites the private key, in a way the compiler does not remove (OPS-4.2).
    fn drop(&mut self) {
        self.private_key.fill(0);
        std::hint::black_box(&mut self.private_key);
    }
}

impl fmt::Debug for TlsIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TlsIdentity(hidden)")
    }
}

/// The name of the header in which the equipment in front writes the client address
/// (API-2.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardedForHeader(HeaderName);

impl ForwardedForHeader {
    /// Checks `name` as an HTTP header name.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] for `doors.api.tls.forwarded_for_header` when it is not one.
    pub fn new(name: &str) -> Result<Self, SettingsError> {
        HeaderName::from_bytes(name.as_bytes())
            .map(Self)
            .map_err(|_| {
                let key = "doors.api.tls.forwarded_for_header".to_owned();
                SettingsError::new(key, SettingsProblem::ValueNotAllowed)
            })
    }

    /// The header name.
    pub(crate) const fn name(&self) -> &HeaderName {
        &self.0
    }
}

/// What is wrong with a setting of the door. No variant carries the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsProblem {
    /// An allowed origin holds a wildcard (API-2.6).
    WildcardOrigin,
    /// `identity.resource` is not an HTTPS address a `WWW-Authenticate` parameter can carry
    /// (IDN-11.2).
    HttpsRequired,
    /// A value outside its form, such as a header name (ADM-2.3).
    ValueNotAllowed,
}

impl SettingsProblem {
    /// The fixed message of the configuration report (ADM-2.11).
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::WildcardOrigin => "wildcard origin not allowed",
            Self::HttpsRequired => "HTTPS required",
            Self::ValueNotAllowed => "value not allowed",
        }
    }

    /// The identifier of the rule the problem breaks (ADM-2.11).
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::WildcardOrigin => "API-2.6",
            Self::HttpsRequired => "IDN-11.2",
            Self::ValueNotAllowed => "ADM-2.3",
        }
    }
}

/// An invalid setting of the door: Accipiter does not start (`ACC_ADM_CONFIG_INVALID`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsError {
    key: String,
    problem: SettingsProblem,
}

impl SettingsError {
    pub(crate) const fn new(key: String, problem: SettingsProblem) -> Self {
        Self { key, problem }
    }

    /// The configuration key of the invalid value, for example `doors.api.allowed_origins[0]`.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// What is wrong with the value.
    #[must_use]
    pub const fn problem(&self) -> SettingsProblem {
        self.problem
    }

    /// The code of the registry: `ACC_ADM_CONFIG_INVALID`.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        ErrorCode::AdmConfigInvalid
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.key, self.problem.message())
    }
}

impl std::error::Error for SettingsError {}
