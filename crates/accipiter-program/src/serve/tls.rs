//! The TLS of each door in direct mode: the certificate chain read from the file
//! `tls.certificate` and the private key from the secret `tls.private_key`, checked before
//! anything else is built (API-2.2, MCP-2.1, OPS-4.1, OPS-4.1a).
//!
//! No failure names a path or a content: an unusable certificate, or a key that does not match
//! it, is `ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls`, or of `doors.mcp.tls`
//! when the MCP door has its own; a key that is not
//! one PEM private key is `ACC_OPS_SECRET_INVALID`.

use accipiter_contracts::common::Door;
use accipiter_door_api::{ApiDoorSettings, DoorSwitch};
use accipiter_door_mcp::McpDoorSettings;
use accipiter_http::{TlsError, TlsIdentity, Transport};
use accipiter_storage::secrets::SecretReader;

use super::installation::doors_on;
use super::{ServeFailure, secrets};
use crate::configuration::{DeclaredDoor, DoorDeclaration, TlsDeclaration};

/// The doors that `serve` starts.
pub(super) struct Doors {
    /// The API door.
    pub(super) api: DoorSwitch,
    /// The MCP door, when it is turned on (MCP-1.5).
    pub(super) mcp: Option<Box<McpDoorSettings>>,
    /// The failure of a certificate that the MCP door cannot use, by whose it is.
    pub(super) mcp_certificate: ServeFailure,
}

impl Doors {
    /// The doors that are turned on (DIS-7.1a).
    pub(super) fn turned_on(&self) -> Vec<Door> {
        doors_on(&self.api, self.mcp.is_some())
    }
}

/// The doors of `declaration`; each one in direct mode, with its certificate chain and private
/// key read and checked.
///
/// # Errors
///
/// [`ServeFailure::TlsCertificate`] or [`ServeFailure::McpTlsCertificate`] when the certificate
/// file cannot be read, holds no PEM certificate or does not match the key; [`ServeFailure::SecretInvalid`] when the key is not
/// one PEM private key or cannot be read; [`ServeFailure::SecretsPermissions`] when the key
/// became readable by another user (OPS-4.1).
pub(super) fn doors(
    declaration: DoorDeclaration,
    secrets: &SecretReader,
) -> Result<Doors, ServeFailure> {
    let DoorDeclaration::On(door) = declaration else {
        return Ok(Doors {
            api: DoorSwitch::Off,
            mcp: None,
            mcp_certificate: ServeFailure::TlsCertificate,
        });
    };
    let DeclaredDoor {
        listen,
        allowed_origins,
        metadata,
        tls,
        held_bytes,
        mcp,
    } = *door;
    let api = ApiDoorSettings {
        listen,
        allowed_origins,
        transport: transport(tls, secrets, ServeFailure::TlsCertificate)?,
        metadata,
        held_bytes,
    };
    let mcp_certificate = match &mcp {
        Some(mcp) if mcp.owns_tls => ServeFailure::McpTlsCertificate,
        _ => ServeFailure::TlsCertificate,
    };
    let mcp = mcp.map(|mcp| -> Result<_, ServeFailure> {
        Ok(Box::new(McpDoorSettings {
            listen: mcp.listen,
            allowed_origins: mcp.allowed_origins,
            transport: transport(mcp.tls, secrets, mcp_certificate)?,
            metadata: mcp.metadata,
            tools_ttl: mcp.tools_ttl,
            inline: mcp.inline,
        }))
    });
    Ok(Doors {
        api: DoorSwitch::On(Box::new(api)),
        mcp: mcp.transpose()?,
        mcp_certificate,
    })
}

/// The transport that `tls` declares; `certificate_failure` is that of a certificate that cannot
/// be used.
fn transport(
    tls: TlsDeclaration,
    secrets: &SecretReader,
    certificate_failure: ServeFailure,
) -> Result<Transport, ServeFailure> {
    Ok(match tls {
        TlsDeclaration::Upstream {
            forwarded_for_header,
        } => Transport::Upstream {
            forwarded_for_header,
        },
        TlsDeclaration::Direct {
            certificate,
            private_key,
        } => {
            let chain = std::fs::read(certificate).map_err(|_| certificate_failure)?;
            let key = secrets
                .tls_private_key(&private_key)
                .map_err(|error| secrets::failure(&error))?;
            let identity = TlsIdentity::new(chain, key.pem().as_bytes().to_vec());
            identity
                .check()
                .map_err(|error| failure(error, certificate_failure))?;
            Transport::Direct(identity)
        }
    })
}

/// The failure of `serve` for a certificate chain and key a door cannot use (API-2.2);
/// `certificate` is that of the chain.
pub(super) const fn failure(error: TlsError, certificate: ServeFailure) -> ServeFailure {
    match error {
        TlsError::PrivateKey => ServeFailure::SecretInvalid,
        TlsError::Certificate | TlsError::Configuration => certificate,
    }
}
