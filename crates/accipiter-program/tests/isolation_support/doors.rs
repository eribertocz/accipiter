//! The API door and the MCP door of the replica.

use std::net::SocketAddr;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use accipiter_core::QueryPath;
use accipiter_door_api::{ApiDoorSettings, DoorSwitch, start};
use accipiter_door_mcp::{InlineLimits, McpDoorSettings};
use accipiter_http::{AllowedOrigins, ResourceMetadata, Transport};

use super::identity;

/// The transport of a door that listens unencrypted.
const fn unencrypted() -> Transport {
    Transport::Upstream {
        forwarded_for_header: None,
    }
}

/// The settings of the MCP door of the replica, which admits the origin of the page of this machine
/// at the port `web_page`.
fn mcp_settings(web_page: Option<u16>) -> McpDoorSettings {
    let origins = web_page.map(|port| format!("http://localhost:{port}"));
    McpDoorSettings {
        listen: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: AllowedOrigins::new(origins.into_iter().collect()).unwrap(),
        transport: unencrypted(),
        metadata: ResourceMetadata::new(identity::MCP_RESOURCE, &[], None).unwrap(),
        tools_ttl: Duration::from_secs(3_600),
        inline: InlineLimits {
            max_rows: 500,
            max_bytes: 256 * 1024,
        },
    }
}

/// Starts the API door and the MCP door of `path` on free ports of the loopback interface,
/// unencrypted, in a thread of their own, and gives their addresses in this order. `web_page` is that
/// of [`mcp_settings`].
pub fn serve(path: QueryPath, web_page: Option<u16>) -> (SocketAddr, SocketAddr) {
    let settings = ApiDoorSettings {
        listen: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: AllowedOrigins::new(Vec::new()).unwrap(),
        transport: unencrypted(),
        metadata: ResourceMetadata::new(identity::RESOURCE, &[], None).unwrap(),
        held_bytes: accipiter_door_api::DEFAULT_HELD_BYTES,
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let path = Arc::new(path);
            path.start_jobs();
            let mcp = accipiter_door_mcp::start(mcp_settings(web_page), Arc::clone(&path));
            let mcp = mcp.await.unwrap();
            let door = start(DoorSwitch::On(Box::new(settings)), path)
                .await
                .unwrap()
                .unwrap();
            let addresses = (door.local_address().unwrap(), mcp.local_address().unwrap());
            sender.send(addresses).unwrap();
            tokio::spawn(mcp.serve());
            door.serve().await;
        });
    });
    receiver.recv_timeout(Duration::from_secs(30)).unwrap()
}
