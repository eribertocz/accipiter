//! An installed replica whose two doors listen, and the requests of an MCP client.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::installation::{Installation, free_address};

/// The resource identifier of the API door.
pub const API: &str = "https://a.test.example";

/// The installation `name` in development mode, with the MCP door `enabled` on another address,
/// which it returns with its resource identifier.
pub fn with_mcp(name: &str, enabled: bool) -> (Installation, SocketAddr, String) {
    let mut installation = Installation::new(name);
    let address = free_address();
    let resource = format!("http://localhost:{}/mcp", address.port());
    installation.configuration = format!(
        "{}[doors.mcp]\nenabled = {enabled}\nresource = \"{resource}\"\nlisten = \"{address}\"\n",
        installation.configuration
    );
    installation.configure();
    (installation, address, resource)
}

/// A connection to `address` on which `text` was sent.
pub fn send(address: SocketAddr, text: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).expect("the door accepts");
    let patience = Some(Duration::from_secs(60));
    stream.set_read_timeout(patience).expect("it is set");
    stream.write_all(text.as_bytes()).expect("it is sent");
    stream
}

/// The whole answer to `text`, a request that closes its connection.
pub fn exchange(address: SocketAddr, text: &str) -> String {
    let mut answer = String::new();
    let _ = send(address, text).read_to_string(&mut answer);
    answer
}

/// The status and the JSON body of `answer`.
pub fn parsed(answer: &str) -> (u16, Value) {
    let status = answer.split(' ').nth(1).and_then(|text| text.parse().ok());
    let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
    let body = serde_json::from_str(body).unwrap_or(Value::Null);
    (status.unwrap_or_default(), body)
}

/// `server/discover` with `token`, over a connection that closes.
pub fn discover(token: &str) -> String {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "server/discover",
        "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
        }},
    })
    .to_string();
    format!(
        "POST /mcp HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nMCP-Protocol-Version: 2026-07-28\r\n\
         Mcp-Method: server/discover\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A read of the capabilities at the API door with `token`.
pub fn capabilities(token: &str) -> String {
    format!(
        "GET /v1/capabilities HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
         Connection: close\r\n\r\n"
    )
}

/// The answer of `POST /dev/token` at `api` for `resource`, if the request names one.
pub fn development_token(api: SocketAddr, resource: Option<&str>) -> (u16, Value) {
    let mut request = json!({"subject": "alice"});
    if let Some(resource) = resource {
        request["resource"] = json!(resource);
    }
    let body = request.to_string();
    parsed(&exchange(
        api,
        &format!(
            "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    ))
}

/// A development token for `resource`.
pub fn token(api: SocketAddr, resource: Option<&str>) -> String {
    let (status, body) = development_token(api, resource);
    assert_eq!(status, 200, "{body}");
    let token = body["access_token"].as_str().expect("it has a token");
    token.to_owned()
}
