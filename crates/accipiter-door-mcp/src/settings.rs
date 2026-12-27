//! The settings of the MCP door: the `[doors.mcp]` keys, checked (MCP-2.1, MCP-2.4a, MCP-2.5).

use std::net::SocketAddr;
use std::time::Duration;

use accipiter_http::{AllowedOrigins, ResourceMetadata, Transport};

/// The settings of a door that listens.
#[derive(Debug)]
pub struct McpDoorSettings {
    /// `listen`: the address and port, another one than that of the API door (MCP-2.1).
    pub listen: SocketAddr,
    /// `allowed_origins` (MCP-2.5).
    pub allowed_origins: AllowedOrigins,
    /// `tls`, or that of the API door without it (MCP-2.1).
    pub transport: Transport,
    /// The protected resource metadata of `resource` (MCP-2.4a).
    pub metadata: ResourceMetadata,
    /// `tools_ttl_seconds`: how long a client may keep the answers of `server/discover` and
    /// `tools/list` (MCP-2.3).
    pub tools_ttl: Duration,
}
