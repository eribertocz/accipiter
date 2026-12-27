//! The form of `doors.mcp.resource`, the resource identifier of the door: the address its clients
//! use (MCP-2.4a).

use accipiter_http::{SettingsError, SettingsProblem};
use axum::http::uri::Authority;

/// The path of the door (MCP-2.1).
pub(crate) const MCP_PATH: &str = "/mcp";

/// The configuration key of the resource identifier.
const KEY: &str = "doors.mcp.resource";

/// The addresses a door may have, by the transport of its installation (MCP-2.4a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorAddress {
    /// `https://<host>[:<port>]/mcp`.
    Https,
    /// `http://localhost:<port>/mcp` with this port, that of the door: an installation with plain
    /// HTTP on one computer (API-2.2a).
    OneComputer(u16),
    /// Either of both: development mode (IDN-12.4).
    Development(u16),
}

impl DoorAddress {
    /// Checks that `resource` is such an address.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] for `doors.mcp.resource`: `HTTPS required` for an `http://` address where
    /// only HTTPS is allowed, or that is not the one of this computer (IDN-11.2), and
    /// `value not allowed` for any other.
    pub fn check(self, resource: &str) -> Result<(), SettingsError> {
        let local = |port: u16| resource == format!("http://localhost:{port}{MCP_PATH}");
        let accepted = match self {
            Self::Https => is_https(resource),
            Self::OneComputer(port) => local(port),
            Self::Development(port) => is_https(resource) || local(port),
        };
        if accepted {
            return Ok(());
        }
        // On one computer the scheme `http` is right, so what is wrong is the rest.
        let plain = resource.starts_with("http://") && !matches!(self, Self::OneComputer(_));
        let problem = if plain {
            SettingsProblem::HttpsRequired
        } else {
            SettingsProblem::ValueNotAllowed
        };
        Err(SettingsError::new(KEY.to_owned(), problem))
    }
}

/// Whether `resource` is `https://<host>[:<port>]/mcp`.
fn is_https(resource: &str) -> bool {
    let authority = resource
        .strip_prefix("https://")
        .and_then(|rest| rest.strip_suffix(MCP_PATH));
    authority.is_some_and(is_host_with_port)
}

/// Whether `text` is a host, with a port of 1 to 65535 or without one, and nothing else: no user
/// information, no path and no character that a `WWW-Authenticate` parameter cannot carry.
fn is_host_with_port(text: &str) -> bool {
    let Ok(authority) = text.parse::<Authority>() else {
        return false;
    };
    let port_ok = match text.strip_prefix(authority.host()) {
        Some("") => true,
        Some(_) => authority.port_u16().is_some_and(|port| port > 0),
        None => false,
    };
    let plain = |byte: u8| byte.is_ascii_graphic() && !matches!(byte, b'@' | b'"' | b'\\' | b'/');
    !authority.host().is_empty() && port_ok && text.bytes().all(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(address: DoorAddress, resource: &str) -> Option<SettingsProblem> {
        address.check(resource).err().map(|error| {
            assert_eq!(error.key(), "doors.mcp.resource");
            error.problem()
        })
    }

    const REFUSED: Option<SettingsProblem> = Some(SettingsProblem::ValueNotAllowed);
    const HTTPS: Option<SettingsProblem> = Some(SettingsProblem::HttpsRequired);

    #[test]
    fn mcp_2_4a_the_address_is_https_with_the_path_mcp() {
        for accepted in [
            "https://accipiter.company.example/mcp",
            "https://accipiter.company.example:8444/mcp",
            "https://[2001:db8::7]:8444/mcp",
        ] {
            for address in [DoorAddress::Https, DoorAddress::Development(8444)] {
                assert_eq!(problem(address, accepted), None, "{accepted}");
            }
        }
        for refused in [
            "https://accipiter.company.example",
            "https://accipiter.company.example/",
            "https://accipiter.company.example/mcp/",
            "https://accipiter.company.example/a/mcp",
            "https://accipiter.company.example/mcp?a=1",
            "https://user@accipiter.company.example/mcp",
            "https://accipiter.company.example:/mcp",
            "https://accipiter.company.example:0/mcp",
            "https://accipiter.company.example:65536/mcp",
            "https://acci\"piter.example/mcp",
            "https:///mcp",
            "https://:8444/mcp",
            "accipiter.company.example/mcp",
            "",
        ] {
            assert_eq!(problem(DoorAddress::Https, refused), REFUSED, "{refused}");
        }
    }

    #[test]
    fn mcp_2_4a_plain_http_is_only_the_port_of_the_door_on_this_computer() {
        let local = "http://localhost:8444/mcp";
        assert_eq!(problem(DoorAddress::OneComputer(8444), local), None);
        assert_eq!(problem(DoorAddress::Development(8444), local), None);
        assert_eq!(problem(DoorAddress::Https, local), HTTPS);
        assert_eq!(problem(DoorAddress::OneComputer(8445), local), REFUSED);
        assert_eq!(problem(DoorAddress::Development(8445), local), HTTPS);
        let remote = "http://accipiter.company.example/mcp";
        assert_eq!(problem(DoorAddress::Https, remote), HTTPS);
        let https = "https://localhost:8444/mcp";
        assert_eq!(problem(DoorAddress::OneComputer(8444), https), REFUSED);
    }
}
