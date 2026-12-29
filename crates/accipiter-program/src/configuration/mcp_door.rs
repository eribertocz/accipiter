//! `[doors.mcp]`: the MCP door turned on or off, its resource identifier, its address, its
//! allowed origins, its TLS and its limits (MCP-1.5, MCP-2.1, MCP-2.4a, MCP-2.5).
//!
//! Turned off, which is the default, its other keys are only checked by the schema.

use std::net::SocketAddr;
use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_door_mcp::{DoorAddress, InlineLimits};
use accipiter_http::{AllowedOrigins, ResourceMetadata, SettingsError, SettingsProblem};
use accipiter_identity::InstallationTransport;
use toml::{Table, Value};

use super::door::{TlsDeclaration, door_error, elsewhere, strings, tls};
use super::form::{
    door_enabled, encrypts, installation_transport, resource, table_at, tls_findings,
};
use super::limits::byte_size;
use super::listen;
use super::merged::Found;
use super::problem::Problem;

/// The dotted key of the door.
const MCP: &str = "doors.mcp";

/// The rows that `query` delivers at most, and their bytes, from 1 KiB to 8 MiB, with their defaults
/// (MCP-4.3).
const INLINE_ROWS: (&str, RangeInclusive<i64>) = ("inline_max_rows", 1..=10_000);
const INLINE_BYTES: (&str, RangeInclusive<u64>) = ("inline_max_bytes", 1024..=8 * 1024 * 1024);

const DEFAULT_INLINE: InlineLimits = InlineLimits {
    max_rows: 500,
    max_bytes: 256 * 1024,
};

/// How long a client may keep the list of tools, in seconds: its range and its default (MCP-2.3).
const TOOLS_TTL: (&str, RangeInclusive<i64>) = ("tools_ttl_seconds", 0..=86_400);
const DEFAULT_TOOLS_TTL: Duration = Duration::from_secs(3600);

/// The settings of an MCP door that is turned on, with its TLS still unread.
#[derive(Debug)]
pub struct DeclaredMcpDoor {
    /// `listen`, or `listen_address` with `listen_port`.
    pub listen: SocketAddr,
    /// `allowed_origins` (MCP-2.5).
    pub allowed_origins: AllowedOrigins,
    /// The protected resource metadata of `resource` (MCP-2.4a).
    pub metadata: ResourceMetadata,
    /// `[doors.mcp.tls]`, or that of the API door without it (MCP-2.1).
    pub tls: TlsDeclaration,
    /// Whether the door has the section `tls` of its own, which its failures name.
    pub owns_tls: bool,
    /// `tools_ttl_seconds` (MCP-2.3).
    pub tools_ttl: Duration,
    /// `inline_max_rows` and `inline_max_bytes` (MCP-4.3).
    pub inline: InlineLimits,
}

/// `[doors.mcp]` with `enabled = true`, if it is so (MCP-1.5).
fn turned_on(table: &Table) -> Option<&Table> {
    let section = table_at(table_at(table, "doors")?, "mcp")?;
    let enabled = section.get("enabled").and_then(Value::as_bool);
    (enabled == Some(true)).then_some(section)
}

/// `doors.mcp.resource` of a door that is turned on (MCP-2.4a).
pub fn mcp_resource(table: &Table) -> Option<&str> {
    turned_on(table)?.get("resource").and_then(Value::as_str)
}

/// Every missing key and every value outside its range or its form of a door that is turned on.
/// It needs the API door on (MCP-1.5).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let Some(section) = turned_on(table) else {
        return;
    };
    if !door_enabled(table) {
        found.push((format!("{MCP}.enabled"), Problem::ValueNotAllowed));
    }
    if !section.contains_key("resource") {
        found.push((format!("{MCP}.resource"), Problem::Required));
    }
    listen::findings(section, MCP, true, found);
    range_findings(section, found);
    // On one computer the settings of the door refuse the whole section (API-2.2a).
    if installation_transport(table) != InstallationTransport::OneComputer
        && let Some(tls) = table_at(section, "tls")
    {
        if encrypts(table) && !tls.contains_key("mode") {
            found.push((format!("{MCP}.tls.mode"), Problem::Required));
        }
        tls_findings(tls, MCP, found);
    }
}

/// Reports each limit of the door that is out of its range.
fn range_findings(section: &Table, found: &mut Vec<Found>) {
    let mut refuse = |key: &str| found.push((format!("{MCP}.{key}"), Problem::ValueNotAllowed));
    for (key, range) in [INLINE_ROWS, TOOLS_TTL] {
        let value = section.get(key).and_then(Value::as_integer);
        if value.is_some_and(|value| !range.contains(&value)) {
            refuse(key);
        }
    }
    let (key, range) = INLINE_BYTES;
    let bytes = section.get(key).and_then(Value::as_str).map(byte_size);
    if bytes.is_some_and(|bytes| bytes.is_none_or(|bytes| !range.contains(&bytes))) {
        refuse(key);
    }
}

/// The metadata of the door, once `doors.mcp.resource` is the address its clients use, another
/// one than `identity.resource` (MCP-2.4a), served by the issuers `servers` under the name `name`.
/// `None` when the door is turned off or the identifier has a problem.
pub fn mcp_metadata(
    table: &Table,
    servers: &[String],
    name: Option<&str>,
    found: &mut Vec<Found>,
) -> Option<ResourceMetadata> {
    let own = mcp_resource(table)?;
    let (listen, _) = listen::listen(turned_on(table)?)?;
    let address = match installation_transport(table) {
        InstallationTransport::Https => DoorAddress::Https,
        InstallationTransport::OneComputer => DoorAddress::OneComputer(listen.port()),
        InstallationTransport::Development => DoorAddress::Development(listen.port()),
    };
    let distinct = || {
        let key = format!("{MCP}.resource");
        let same = SettingsError::new(key, SettingsProblem::ValueNotAllowed);
        (own != resource(table)).then_some(()).ok_or(same)
    };
    let document = if own.starts_with("http://") {
        ResourceMetadata::on_one_computer
    } else {
        ResourceMetadata::new
    };
    address
        .check(own)
        .and_then(|()| distinct())
        .and_then(|()| document(own, servers, name))
        .map_err(|error| found.push(door_error(&error)))
        .ok()
}

/// The declaration of the door, next to an API door that listens on `api_listen` with `api_tls`;
/// `None` when it is turned off, or has a problem, which is reported.
pub fn mcp_door(
    table: &Table,
    metadata: Option<ResourceMetadata>,
    (api_listen, api_tls): (SocketAddr, Option<&TlsDeclaration>),
    found: &mut Vec<Found>,
) -> Option<DeclaredMcpDoor> {
    let section = turned_on(table)?;
    let transport = installation_transport(table);
    let (listen, listen_key) = listen::listen(section)?;
    // Port 0 asks for any free port, never for the one of the other door.
    let taken = listen == api_listen && listen.port() != 0;
    let refused = elsewhere(transport, listen).or(taken.then_some(Problem::ValueNotAllowed));
    if let Some(problem) = refused {
        found.push((format!("{MCP}.{listen_key}"), problem));
    }
    let origins = AllowedOrigins::under(MCP, strings(section, "allowed_origins"))
        .map_err(|error| found.push(door_error(&error)))
        .ok();
    let mut own_tls = table_at(section, "tls");
    if transport == InstallationTransport::OneComputer && own_tls.take().is_some() {
        found.push((format!("{MCP}.tls"), Problem::TlsWithPlainHttp));
    }
    let tls = match own_tls {
        Some(own) => tls(Some(own), MCP, found),
        None => api_tls.cloned(),
    };
    let tools_ttl = section.get(TOOLS_TTL.0).and_then(Value::as_integer);
    let tools_ttl = tools_ttl.and_then(|seconds| u64::try_from(seconds).ok());
    Some(DeclaredMcpDoor {
        listen,
        allowed_origins: origins?,
        metadata: metadata?,
        tls: tls?,
        owns_tls: own_tls.is_some(),
        tools_ttl: tools_ttl.map_or(DEFAULT_TOOLS_TTL, Duration::from_secs),
        inline: inline(section),
    })
}

/// The most that a result of `query` has to be delivered with its rows (MCP-4.3).
fn inline(section: &Table) -> InlineLimits {
    let rows = section.get(INLINE_ROWS.0).and_then(Value::as_integer);
    let bytes = section.get(INLINE_BYTES.0).and_then(Value::as_str);
    InlineLimits {
        max_rows: rows
            .and_then(|rows| u64::try_from(rows).ok())
            .unwrap_or(DEFAULT_INLINE.max_rows),
        max_bytes: bytes
            .and_then(byte_size)
            .unwrap_or(DEFAULT_INLINE.max_bytes),
    }
}

#[cfg(test)]
mod tests;
