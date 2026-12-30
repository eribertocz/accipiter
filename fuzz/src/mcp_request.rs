//! The whole handling of an HTTP request by the MCP door, in process, with the core over the test
//! implementations of its interfaces (MCP-2, MCP-3).

use crate::answers::{Kind, check_answers};
use crate::api_request::exchange;
use crate::helpers::mcp::memory::{connect, paused};

/// Sends `input` to a new door over one connection, as the bytes of its client, and checks every
/// answer, as [`api_request`](crate::api_request()) does with the other door.
pub fn mcp_request(input: &[u8]) {
    let answers = paused().block_on(async { exchange(connect().await, input).await });
    check_answers(Kind::Mcp, &answers);
}
