//! The settings of the API door: the `[doors.api]` keys, checked (API-1.4, API-2.2, API-2.6,
//! IDN-11.2).

use std::net::SocketAddr;

use accipiter_http::{AllowedOrigins, ResourceMetadata, Transport};

/// The bytes of an `arrow` result held before the first one is sent, when `[doors.api]` does not say:
/// 8 MiB **[Default]** (API-3.5).
pub const DEFAULT_HELD_BYTES: usize = 8 << 20;

/// Whether the door listens (API-1.4).
#[derive(Debug)]
pub enum DoorSwitch {
    /// `enabled = false`: the door does not listen on its port (API-1.4, RDM-4.2).
    Off,
    /// `enabled = true`, with the settings of the door.
    On(Box<ApiDoorSettings>),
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
    /// `buffer_before_first_byte`: the bytes of an `arrow` result held before the first one is sent
    /// (API-3.5).
    pub held_bytes: usize,
}
