//! `[doors.api]`: the door turned on or off, its address, its allowed origins and who encrypts
//! its connections (API-1.4, API-2.2, API-2.6, IDN-12.4, ADM-2.9).
//!
//! With `tls.mode = "direct"` the certificate chain and the private key are only named here: the
//! file `tls.certificate` and the secret `tls.private_key` are read when `serve` starts (API-2.2,
//! OPS-4.1). With `"upstream"` the two keys are not read.

use std::net::SocketAddr;
use std::path::PathBuf;

use accipiter_door_api::{AllowedOrigins, ForwardedForHeader, ResourceMetadata, SettingsError};
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::{development_mode, door_enabled, table_at};
use super::merged::Found;
use super::problem::Problem;
use super::schema::SECRET_PREFIX;

/// The door as the configuration declares it, before its certificate and key are read.
#[derive(Debug)]
pub enum DoorDeclaration {
    /// `enabled = false`: the door does not listen on its port (API-1.4).
    Off,
    /// `enabled = true`, with what the door is built from. Boxed: the declared door is much
    /// larger than `Off`, above all on Windows where a path is wider.
    On(Box<DeclaredDoor>),
}

/// The settings of a door that listens, with its TLS still unread.
#[derive(Debug)]
pub struct DeclaredDoor {
    /// `listen`: the address and port (API-2.2).
    pub listen: SocketAddr,
    /// `allowed_origins` (API-2.6).
    pub allowed_origins: AllowedOrigins,
    /// The protected resource metadata (IDN-11.2).
    pub metadata: ResourceMetadata,
    /// `tls.mode`, with what it needs.
    pub tls: TlsDeclaration,
}

/// `tls.mode`: who encrypts the connection (API-2.1, API-2.2).
#[derive(Debug)]
pub enum TlsDeclaration {
    /// `direct`: Accipiter offers TLS 1.3 with this certificate chain and private key.
    Direct {
        /// `tls.certificate`: the file of the certificate chain, in PEM.
        certificate: PathBuf,
        /// `tls.private_key`: the secret of the private key (OPS-4.1a).
        private_key: SecretReference,
    },
    /// `upstream`: equipment in front terminates TLS.
    Upstream {
        /// `tls.forwarded_for_header`, if set (API-2.10).
        forwarded_for_header: Option<ForwardedForHeader>,
    },
}

/// A problem of a setting of the door, on its key.
pub(super) fn door_error(error: &SettingsError) -> Found {
    (error.key().to_owned(), Problem::Door(error.problem()))
}

/// The strings of the list at `key` of `table`.
fn strings(table: &Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The door declaration; turned on, its settings (API-1.4, API-2.2, API-2.6, IDN-12.4).
pub(super) fn door(
    table: &Table,
    metadata: Option<ResourceMetadata>,
    found: &mut Vec<Found>,
) -> Option<DoorDeclaration> {
    if !door_enabled(table) {
        return Some(DoorDeclaration::Off);
    }
    let api = table_at(table, "doors").and_then(|doors| table_at(doors, "api"));
    let listen = api
        .and_then(|api| api.get("listen"))
        .and_then(Value::as_str)
        .and_then(|listen| listen.parse::<SocketAddr>().ok());
    // The form stage reports a missing or malformed `listen` first; a problem is pushed here
    // too, so that the report never ends without a line.
    let (Some(api), Some(listen)) = (api, listen) else {
        found.push(("doors.api.listen".to_owned(), Problem::Required));
        return None;
    };
    if development_mode(table) && !listen.ip().is_loopback() {
        found.push(("doors.api.listen".to_owned(), Problem::LoopbackRequired));
    }
    let origins = AllowedOrigins::new(strings(api, "allowed_origins"))
        .map_err(|error| found.push(door_error(&error)))
        .ok();
    let tls = tls(table_at(api, "tls"), found);
    Some(DoorDeclaration::On(Box::new(DeclaredDoor {
        listen,
        allowed_origins: origins?,
        metadata: metadata?,
        tls: tls?,
    })))
}

/// `[doors.api.tls]`. With `mode = "direct"`, its certificate file and its key secret: a
/// missing one is `required` (ADM-2.9), a reference that names no file is `value not allowed`.
/// Otherwise upstream, which is also development mode without a mode (IDN-12.4).
fn tls(tls: Option<&Table>, found: &mut Vec<Found>) -> Option<TlsDeclaration> {
    let get = |key: &str| tls.and_then(|tls| tls.get(key)).and_then(Value::as_str);
    if get("mode") != Some("direct") {
        let forwarded_for_header =
            get("forwarded_for_header").and_then(|name| ForwardedForHeader::new(name).ok());
        return Some(TlsDeclaration::Upstream {
            forwarded_for_header,
        });
    }
    let certificate = get("certificate").map(PathBuf::from);
    if certificate.is_none() {
        found.push(("doors.api.tls.certificate".to_owned(), Problem::Required));
    }
    let private_key = get("private_key").map(|reference| {
        let name = reference
            .strip_prefix(SECRET_PREFIX)
            .and_then(SecretReference::named);
        if name.is_none() {
            found.push((
                "doors.api.tls.private_key".to_owned(),
                Problem::ValueNotAllowed,
            ));
        }
        name
    });
    if private_key.is_none() {
        found.push(("doors.api.tls.private_key".to_owned(), Problem::Required));
    }
    Some(TlsDeclaration::Direct {
        certificate: certificate?,
        private_key: private_key??,
    })
}
