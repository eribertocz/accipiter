//! Why `serve` does not start, and the line it reports for each reason.

use accipiter_contracts::codes::StartupCode;
use accipiter_identity::HyperTransportError;
use accipiter_storage::places::{StorageCode, StorageError};

/// Why `serve` stopped before it served. Each line is fixed: no address, no system message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServeFailure {
    /// The API door cannot listen on its address (API-2.2).
    Listen,
    /// The MCP door cannot listen on its address (MCP-2.1).
    McpListen,
    /// The certificate chain of the door in direct mode cannot be read, holds no PEM
    /// certificate, or does not match the private key (API-2.2).
    TlsCertificate,
    /// The same for the certificate chain that the MCP door has of its own (MCP-2.1).
    McpTlsCertificate,
    /// The certificate authorities of the platform cannot be read, so issuer keys cannot be
    /// fetched (IDN-2.4).
    CertificateAuthorities,
    /// The file of `identity.tls_trust_bundle` is not valid (IDN-2.4a).
    TrustBundleInvalid,
    /// The randomness failed while generating the keys of the test issuer (IDN-12.5).
    Randomness,
    /// The runtime cannot be created.
    Runtime,
    /// The stop signal cannot be awaited: its handler cannot be installed.
    Signal,
    /// The exporters of the telemetry cannot be built (OPS-5.1).
    Telemetry,
    /// The secrets directory may be read by another user (OPS-4.1).
    SecretsPermissions,
    /// A secret does not have the form its use requires: a client secret of introspection that
    /// is not a password (IDN-9.5), or a TLS private key that is not one PEM private key
    /// (API-2.2), among others (OPS-4.1a).
    SecretInvalid,
    /// Two uses share the same key: the configuration keys `first` and `second` (OPS-4.3a).
    KeyReused {
        /// The configuration key read first.
        first: &'static str,
        /// The configuration key read second.
        second: &'static str,
    },
    /// The `accipiter-worker` binary is not next to the main one (OPS-1.1).
    WorkerMissing,
    /// The memory the replica declares exceeds `limits.total_memory_budget` (LIM-2.6).
    MemoryBudget,
    /// The worker processes cannot start (EXD-1.3).
    WorkersUnavailable,
    /// The audit log cannot start (AUD-1.1).
    AuditUnavailable,
    /// A place cannot be opened, or does not honor conditional writes (OPS-2.1, OPS-2.3).
    Storage(StorageCode),
}

impl ServeFailure {
    /// The line `serve` prints on standard output.
    pub fn line(self) -> String {
        match self {
            Self::Storage(code) => format!("{}: {}\n", code.text(), code.message()),
            Self::KeyReused { first, second } => {
                let code = StartupCode::OpsKeyReused;
                format!("{}: {} ({first}, {second})\n", code.text(), code.message())
            }
            other => other.fixed_line().to_owned(),
        }
    }

    /// The fixed line of a failure that is not of a place.
    const fn fixed_line(self) -> &'static str {
        match self {
            Self::Listen => "ACC_INTERNAL: cannot listen on doors.api.listen\n",
            Self::McpListen => "ACC_INTERNAL: cannot listen on doors.mcp.listen\n",
            Self::McpTlsCertificate => {
                "ACC_INTERNAL: cannot use the TLS certificate of doors.mcp.tls\n"
            }
            Self::TlsCertificate => {
                "ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls\n"
            }
            Self::CertificateAuthorities => {
                "ACC_INTERNAL: cannot read the certificate authorities\n"
            }
            Self::TrustBundleInvalid => {
                "ACC_IDN_TRUST_BUNDLE_INVALID: The file of trusted authorities is not valid.\n"
            }
            Self::Randomness => "ACC_INTERNAL: the randomness failed\n",
            Self::Runtime => "ACC_INTERNAL: cannot start the runtime\n",
            Self::Signal => "ACC_INTERNAL: cannot wait for the stop signal\n",
            Self::Telemetry => "ACC_INTERNAL: cannot start the telemetry export\n",
            Self::SecretsPermissions => {
                "ACC_OPS_SECRETS_PERMISSIONS: The secrets store has unsafe permissions.\n"
            }
            Self::SecretInvalid => {
                "ACC_OPS_SECRET_INVALID: A secret does not have the form its use requires.\n"
            }
            Self::WorkerMissing => "ACC_INTERNAL: the accipiter-worker binary is missing\n",
            Self::MemoryBudget => {
                "ACC_LIM_MEMORY_BUDGET: The declared memory exceeds the budget.\n"
            }
            Self::WorkersUnavailable => "ACC_INTERNAL: cannot start the worker processes\n",
            Self::AuditUnavailable => {
                "ACC_AUD_UNAVAILABLE: The audit log is unavailable. Try again later.\n"
            }
            Self::Storage(_) | Self::KeyReused { .. } => "",
        }
    }
}

impl From<HyperTransportError> for ServeFailure {
    fn from(error: HyperTransportError) -> Self {
        match error {
            HyperTransportError::RootCertificatesUnavailable => Self::CertificateAuthorities,
            HyperTransportError::TrustBundleInvalid => Self::TrustBundleInvalid,
        }
    }
}

impl From<StorageError> for ServeFailure {
    fn from(error: StorageError) -> Self {
        Self::Storage(error.code())
    }
}
