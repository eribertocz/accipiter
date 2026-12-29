//! One door: the MCP door, read-only, for the AI agents of other makers (MCP-1).
//!
//! The door only translates (MCP-1.1): it reads each HTTP request, asks the core to authenticate
//! it, checks its JSON-RPC message in the order of MCP-2.2a and writes the response. It speaks the
//! Model Context Protocol `2026-07-28` over Streamable HTTP, without a session and without an SDK
//! (MCP-2.1, TEC-3.3). What it does with HTTP as the API door does is in `accipiter-http`
//! (ENG-1.6).
//!
//! In 0.10.0 it [starts](start) on a port of its own and serves:
//!
//! - `POST /mcp`, with a token for this door (MCP-2.4b): `server/discover` (MCP-2.3),
//!   `tools/list`, with the tools that the token may call (MCP-3.2), and `tools/call`. Each of the
//!   sixteen tools runs one function of the core and answers the same document as that function at
//!   the API door, but for a result of `query`, which has no rows over the [limits](InlineLimits)
//!   of this door (MCP-3.8, MCP-4.3);
//! - the metadata of its own resource identifier, without a token, at two addresses (MCP-2.4a).
//!
//! The resource identifier of the door is the address its clients use, which [`DoorAddress`]
//! checks:
//!
//! ```
//! use accipiter_door_mcp::DoorAddress;
//!
//! assert!(DoorAddress::Https.check("https://accipiter.company.example:8444/mcp").is_ok());
//! assert!(DoorAddress::Https.check("https://accipiter.company.example:8444").is_err());
//! ```

#![forbid(unsafe_code)]

mod address;
mod calls;
mod checks;
mod handler;
mod headers;
mod message;
mod methods;
mod progress;
mod protocol_error;
mod results;
mod schema;
mod server;
mod settings;
mod tool;

pub use address::DoorAddress;
pub use server::{DoorError, McpDoor, start};
pub use settings::{InlineLimits, McpDoorSettings};
