//! `[doors.api]`: the door turned on or off, its address, its allowed origins and who encrypts
//! its connections (API-1.4, API-2.2, API-2.6, IDN-12.4, ADM-2.9).
//!
//! With `tls.mode = "direct"` the certificate chain and the private key are only named here: the
//! file `tls.certificate` and the secret `tls.private_key` are read when `serve` starts (API-2.2,
//! OPS-4.1). With `"upstream"` the two keys are not read.

use std::net::SocketAddr;
use std::path::PathBuf;

use accipiter_http::{AllowedOrigins, ForwardedForHeader, ResourceMetadata, SettingsError};
use accipiter_identity::InstallationTransport;
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::{API, api_door, door_enabled, installation_transport, table_at};
use super::listen;
use super::mcp_door::{DeclaredMcpDoor, mcp_door};
use super::merged::Found;
use super::problem::Problem;
use super::secret_files::secret_reference;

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
    /// `listen`, or `listen_address` with `listen_port`: the address and port (API-2.2,
    /// ADM-10.7).
    pub listen: SocketAddr,
    /// `allowed_origins` (API-2.6).
    pub allowed_origins: AllowedOrigins,
    /// The protected resource metadata (IDN-11.2).
    pub metadata: ResourceMetadata,
    /// `tls.mode`, with what it needs.
    pub tls: TlsDeclaration,
    /// `buffer_before_first_byte`, in bytes (API-3.5).
    pub held_bytes: usize,
    /// The MCP door, when it is turned on too: it needs this one (MCP-1.5).
    pub mcp: Option<DeclaredMcpDoor>,
}

/// The protected resource metadata of each door, when it could be built.
#[derive(Debug)]
pub(super) struct DoorsMetadata {
    /// Of the API door (IDN-11.2).
    pub(super) api: Option<ResourceMetadata>,
    /// Of the MCP door, when it is turned on (MCP-2.4a).
    pub(super) mcp: Option<ResourceMetadata>,
}

/// `tls.mode`: who encrypts the connection (API-2.1, API-2.2).
#[derive(Clone, Debug)]
pub enum TlsDeclaration {
    /// `direct`: Accipiter offers TLS 1.3 with this certificate chain and private key.
    Direct {
        /// `tls.certificate`: the file of the certificate chain, in PEM.
        certificate: PathBuf,
        /// `tls.private_key`: the secret of the private key (OPS-4.1a).
        private_key: SecretReference,
    },
    /// The door itself does not encrypt: with `upstream`, equipment in front terminates TLS; in
    /// development mode and with plain HTTP on one computer, nothing does (IDN-12.4, API-2.2a).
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
pub(super) fn strings(table: &Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The doors that this version does not offer yet.
const LATER_DOORS: [&str; 1] = ["sql"];

/// Reports each door of [`LATER_DOORS`] that is turned on as `not yet available`; the other keys
/// of one that is not are only checked in form (ADM-2.12).
fn later_doors(table: &Table, found: &mut Vec<Found>) {
    let doors = table_at(table, "doors");
    for name in LATER_DOORS {
        let door = doors.and_then(|doors| table_at(doors, name));
        let enabled = door.and_then(|door| door.get("enabled"));
        if enabled.and_then(Value::as_bool) == Some(true) {
            found.push((format!("doors.{name}.enabled"), Problem::NotYetAvailable));
        }
    }
}

/// The declaration of the door `api`; turned on, its settings, with those of the MCP door that
/// needs it, holding `held_bytes` of an answer before its first byte leaves (API-1.4, API-2.2, API-2.6, IDN-12.4, MCP-1.5). A door of a later version must not be turned on (ADM-2.12).
pub(super) fn door(
    table: &Table,
    metadata: DoorsMetadata,
    held_bytes: usize,
    found: &mut Vec<Found>,
) -> Option<DoorDeclaration> {
    later_doors(table, found);
    let api = api_door(table);
    let transport = installation_transport(table);
    let mut section = api.and_then(|api| table_at(api, "tls"));
    if transport == InstallationTransport::OneComputer && section.take().is_some() {
        found.push(("doors.api.tls".to_owned(), Problem::TlsWithPlainHttp));
    }
    if !door_enabled(table) {
        return Some(DoorDeclaration::Off);
    }
    let listen = api.and_then(listen::listen);
    // The form stage reports a missing or malformed `listen` first; a problem is pushed here
    // too, so that the report never ends without a line.
    let (Some(api), Some((listen, listen_key))) = (api, listen) else {
        found.push(("doors.api.listen".to_owned(), Problem::Required));
        return None;
    };
    if let Some(problem) = elsewhere(transport, listen) {
        found.push((format!("{API}.{listen_key}"), problem));
    }
    let origins = AllowedOrigins::new(strings(api, "allowed_origins"))
        .map_err(|error| found.push(door_error(&error)))
        .ok();
    let tls = tls(section, API, found);
    let mcp = mcp_door(table, metadata.mcp, (listen, tls.as_ref()), found);
    Some(DoorDeclaration::On(Box::new(DeclaredDoor {
        listen,
        allowed_origins: origins?,
        metadata: metadata.api?,
        tls: tls?,
        held_bytes,
        mcp,
    })))
}

/// The problem of a door that listens on `listen` in an installation of `transport` that serves
/// this computer only (API-2.2a, IDN-12.4).
pub(super) fn elsewhere(transport: InstallationTransport, listen: SocketAddr) -> Option<Problem> {
    let problem = match transport {
        InstallationTransport::Https => return None,
        InstallationTransport::OneComputer => Problem::PlainHttpLoopbackRequired,
        InstallationTransport::Development => Problem::LoopbackRequired,
    };
    (!listen.ip().is_loopback()).then_some(problem)
}

/// The section `tls` of the door whose dotted key is `door`. With `mode = "direct"`, its certificate file and its key secret: a
/// missing one is `required` (ADM-2.9), a reference that names no file is `value not allowed`.
/// Otherwise upstream, which is also development mode without a mode (IDN-12.4) and plain HTTP on
/// one computer, which has no section (API-2.2a).
pub(super) fn tls(
    tls: Option<&Table>,
    door: &str,
    found: &mut Vec<Found>,
) -> Option<TlsDeclaration> {
    let report = |key: &str, problem| (format!("{door}.tls.{key}"), problem);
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
        found.push(report("certificate", Problem::Required));
    }
    let private_key = get("private_key").map(|reference| {
        let name = secret_reference(reference);
        if name.is_none() {
            found.push(report("private_key", Problem::ValueNotAllowed));
        }
        name
    });
    if private_key.is_none() {
        found.push(report("private_key", Problem::Required));
    }
    Some(TlsDeclaration::Direct {
        certificate: certificate?,
        private_key: private_key??,
    })
}
