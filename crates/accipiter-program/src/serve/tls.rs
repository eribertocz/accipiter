//! The TLS of the API door in direct mode: the certificate chain read from the file
//! `tls.certificate` and the private key from the secret `tls.private_key`, checked before
//! anything else is built (API-2.2, OPS-4.1, OPS-4.1a).
//!
//! No failure names a path or a content: an unusable certificate, or a key that does not match
//! it, is `ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls`; a key that is not
//! one PEM private key is `ACC_OPS_SECRET_INVALID`.

use accipiter_door_api::{ApiDoorSettings, DoorSwitch};
use accipiter_http::{TlsError, TlsIdentity, Transport};
use accipiter_storage::secrets::SecretReader;

use super::{ServeFailure, secrets};
use crate::configuration::{DeclaredDoor, DoorDeclaration, TlsDeclaration};

/// The door switch of `declaration`; in direct mode, with its certificate chain and private
/// key read and checked.
///
/// # Errors
///
/// [`ServeFailure::TlsCertificate`] when the certificate file cannot be read, holds no PEM
/// certificate or does not match the key; [`ServeFailure::SecretInvalid`] when the key is not
/// one PEM private key or cannot be read; [`ServeFailure::SecretsPermissions`] when the key
/// became readable by another user (OPS-4.1).
pub(super) fn door_switch(
    declaration: DoorDeclaration,
    secrets: &SecretReader,
) -> Result<DoorSwitch, ServeFailure> {
    let DoorDeclaration::On(door) = declaration else {
        return Ok(DoorSwitch::Off);
    };
    let DeclaredDoor {
        listen,
        allowed_origins,
        metadata,
        tls,
    } = *door;
    let transport = match tls {
        TlsDeclaration::Upstream {
            forwarded_for_header,
        } => Transport::Upstream {
            forwarded_for_header,
        },
        TlsDeclaration::Direct {
            certificate,
            private_key,
        } => {
            let chain = std::fs::read(certificate).map_err(|_| ServeFailure::TlsCertificate)?;
            let key = secrets
                .tls_private_key(&private_key)
                .map_err(|error| secrets::failure(&error))?;
            let identity = TlsIdentity::new(chain, key.pem().as_bytes().to_vec());
            identity.check().map_err(failure)?;
            Transport::Direct(identity)
        }
    };
    Ok(DoorSwitch::On(ApiDoorSettings {
        listen,
        allowed_origins,
        transport,
        metadata,
    }))
}

/// The failure of `serve` for a certificate chain and key the door cannot use (API-2.2).
pub(super) const fn failure(error: TlsError) -> ServeFailure {
    match error {
        TlsError::PrivateKey => ServeFailure::SecretInvalid,
        TlsError::Certificate | TlsError::Configuration => ServeFailure::TlsCertificate,
    }
}
